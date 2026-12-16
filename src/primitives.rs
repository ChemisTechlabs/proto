//! Per-primitive prop structs: the typed contract behind each primitive's
//! `props` map (docs/ir-primitives.md §2, docs/ir.md §3).
//!
//! The load parse keeps `props` untyped ([`crate::values::IrValue`]) on
//! purpose — component props (`@props.x`) and token refs (`$...`) stay strings
//! until references are resolved. The validation pass then reads the map into
//! the struct of the resolved type ([`crate::values::IrValue::to_typed`]), so
//! the errors of docs/ir-lifecycle.md §2 step 3 come straight from serde:
//!
//! - unknown prop -> `unknown field ...` (`deny_unknown_fields`);
//! - wrong value kind -> `invalid type ...`;
//! - missing required -> `missing field ...`.
//!
//! Reference pages: prop tables in docs/ir-primitives.md, geometry in
//! docs/ir-styles.md §1, bindings/states in docs/ir-data-events.md.
//!
//! Model notes (documented there, decided with the fixtures):
//!
//! - **Sizing is every node's**: `width`, `height`, `min/max_width/height` are
//!   accepted by leaves too — a `select`, `slider`, `text_input` or `image`
//!   has to declare its own size somewhere, and `style` holds no geometry.
//!   Layout/scroll/spacing (`layout`, `scroll`, `gap`, `padding`, `margin`,
//!   `align`, `justify`, grid) stay box-only.
//! - **`disabled`/`readonly` are data, not paint**: a control can start
//!   disabled/read-only; the `disabled` interaction state stays the styling
//!   layer.
//!
//! Out of scope here (see [`mod@crate::validate`]): token refs (`$...`) are only
//! shape-checked, never resolved (needs the DTCG reader, pipeline step 6).

use crate::node::NodeType;
use crate::values::{FnRef, IrValue, TokenRef};
use serde::de::{self, Deserializer, SeqAccess, Visitor};
use serde::{Deserialize, Serialize};
use std::fmt;

// ---------------------------------------------------------------------------
// Value types
// ---------------------------------------------------------------------------

/// A DTCG token reference (`$group.name`). The prefix is checked at load; the
/// reference itself is resolved in pipeline step 6.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct Token(pub String);

impl Token {
    /// Validate and wrap a token reference string.
    pub fn parse(s: &str) -> Result<Self, String> {
        if TokenRef::is_valid(s) {
            Ok(Token(s.to_string()))
        } else {
            Err(format!(
                "expected a token reference `$group.name`, found `{s}`"
            ))
        }
    }

    /// The reference as written in the file.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<'de> Deserialize<'de> for Token {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct TokenVisitor;

        impl Visitor<'_> for TokenVisitor {
            type Value = Token;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a token reference `$group.name`")
            }

            fn visit_str<E: de::Error>(self, value: &str) -> Result<Token, E> {
                Token::parse(value).map_err(E::custom)
            }
        }

        deserializer.deserialize_str(TokenVisitor)
    }
}

/// A named Rhai function reference (`fn:name`), used by `text_input.validator`
/// and `visible`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct FnName(pub String);

impl<'de> Deserialize<'de> for FnName {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct FnVisitor;

        impl Visitor<'_> for FnVisitor {
            type Value = FnName;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a function reference `fn:name`")
            }

            fn visit_str<E: de::Error>(self, value: &str) -> Result<FnName, E> {
                if FnRef::is_valid(value) {
                    Ok(FnName(value.to_string()))
                } else {
                    Err(E::custom(format!(
                        "expected a function reference `fn:name`, found `{value}`"
                    )))
                }
            }
        }

        deserializer.deserialize_str(FnVisitor)
    }
}

/// Integer or float literal. The file format writes whole numbers bare
/// (`max: 100`), so both shapes are accepted.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Number {
    Int(i64),
    Float(f64),
}

/// Own sizing: `( mode: "fixed", value: 20 )`, `( mode: "fill" )`,
/// `( mode: "hug" )` (docs/ir-styles.md §1).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum Sizing {
    /// Own measurement; the value is a literal (token refs go through `Size`).
    Fixed { value: Number },
    /// Expand to what the parent gives.
    Fill,
    /// Intrinsic size.
    Hug,
}

/// `width` / `height` of any node: a token ref (`$size.4`) or a sizing composite.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Size {
    Token(Token),
    Sizing(Sizing),
}

/// `min/max_width/height`: a token ref or a literal number.
#[derive(Debug, Clone, PartialEq)]
pub enum Measure {
    Number(Number),
    Token(Token),
}

impl<'de> Deserialize<'de> for Measure {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct MeasureVisitor;

        impl Visitor<'_> for MeasureVisitor {
            type Value = Measure;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a token reference or a number")
            }

            fn visit_str<E: de::Error>(self, value: &str) -> Result<Measure, E> {
                Token::parse(value).map(Measure::Token).map_err(E::custom)
            }

            fn visit_i64<E: de::Error>(self, value: i64) -> Result<Measure, E> {
                Ok(Measure::Number(Number::Int(value)))
            }

            fn visit_u64<E: de::Error>(self, value: u64) -> Result<Measure, E> {
                Ok(Measure::Number(Number::Int(value as i64)))
            }

            fn visit_f64<E: de::Error>(self, value: f64) -> Result<Measure, E> {
                Ok(Measure::Number(Number::Float(value)))
            }
        }

        deserializer.deserialize_any(MeasureVisitor)
    }
}

impl Serialize for Measure {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Measure::Number(number) => number.serialize(serializer),
            Measure::Token(token) => token.serialize(serializer),
        }
    }
}

/// Box spacing: one token ref or 1-4 token refs (top / right / bottom / left).
#[derive(Debug, Clone, PartialEq)]
pub enum Spacing {
    /// One value, every edge.
    All(Token),
    /// 1-4 values, CSS shorthand order.
    Edges(Vec<Token>),
}

impl Spacing {
    /// The references in declaration order.
    pub fn refs(&self) -> &[Token] {
        match self {
            Spacing::All(one) => std::slice::from_ref(one),
            Spacing::Edges(many) => many,
        }
    }
}

impl<'de> Deserialize<'de> for Spacing {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct SpacingVisitor;

        impl<'de> Visitor<'de> for SpacingVisitor {
            type Value = Spacing;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a token reference or 1-4 token references")
            }

            fn visit_str<E: de::Error>(self, value: &str) -> Result<Spacing, E> {
                Token::parse(value).map(Spacing::All).map_err(E::custom)
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Spacing, A::Error> {
                let mut refs = Vec::new();
                while let Some(one) = seq.next_element::<Token>()? {
                    refs.push(one);
                }
                if refs.is_empty() || refs.len() > 4 {
                    return Err(de::Error::custom(format!(
                        "expected 1-4 token references, found {}",
                        refs.len()
                    )));
                }
                Ok(Spacing::Edges(refs))
            }
        }

        deserializer.deserialize_any(SpacingVisitor)
    }
}

impl Serialize for Spacing {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Spacing::All(one) => one.serialize(serializer),
            Spacing::Edges(many) => many.serialize(serializer),
        }
    }
}

/// Main-axis layout of a box (docs/ir-styles.md §1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    Row,
    Column,
    Grid,
    Stack,
}

/// Scroll behaviour of a box; the canvas draws the scrollbar itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scroll {
    None,
    Vertical,
    Horizontal,
    Both,
}

/// Cross-axis alignment of a box's children.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Align {
    Start,
    Center,
    End,
    Stretch,
}

/// Main-axis distribution of a box's children.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Justify {
    Start,
    Center,
    End,
    Between,
    Around,
}

/// One grid track: `( track: "fill" )`, `( track: "fixed", value: 120 )`,
/// `( track: "adaptive", min: 140 )`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "track", rename_all = "snake_case")]
pub enum GridTrack {
    Fixed { value: Number },
    Fill,
    Adaptive { min: Number },
}

/// `position` of a child inside a `layout: "stack"` box: an anchor plus an
/// optional pixel offset (default: centered).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StackPosition {
    /// Anchor node id (or the default center anchor).
    pub anchor: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<crate::values::Position>,
}

/// Object-fit of an `image`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObjectFit {
    Fill,
    Cover,
    Contain,
    None,
    #[serde(rename = "scale-down")]
    ScaleDown,
}

/// Keyboard/validation kind of a `text_input`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InputType {
    Text,
    Email,
    Password,
    Number,
    Search,
}

/// Typed look of a `button`; never a class (docs/ir-styles.md §2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ButtonVariant {
    Primary,
    Secondary,
    Ghost,
}

/// Local cropping rectangle of an imported `image`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rect {
    pub x: Number,
    pub y: Number,
    pub width: Number,
    pub height: Number,
}

/// Point, used by `image.position`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Point {
    pub x: Number,
    pub y: Number,
}

// ---------------------------------------------------------------------------
// Struct generation
// ---------------------------------------------------------------------------

/// Define a prop struct plus the list of names it accepts.
///
/// Every field is either `required` (plain field: absence is a serde
/// `missing field` error) or `optional` (defaults to `None`, omitted when
/// serializing), matching the required column of the prop tables.
macro_rules! props_struct {
    (
        $(#[$meta:meta])*
        pub struct $name:ident {
            required { $( $(#[$rmeta:meta])* $rfield:ident : $rty:ty ),* $(,)? }
            optional { $( $(#[$ometa:meta])* $ofield:ident : $oty:ty ),* $(,)? }
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
        #[serde(deny_unknown_fields)]
        pub struct $name {
            $(
                $(#[$rmeta])*
                pub $rfield: $rty,
            )*
            $(
                $(#[$ometa])*
                #[serde(default, skip_serializing_if = "Option::is_none")]
                pub $ofield: Option<$oty>,
            )*
        }

        impl $name {
            /// Every prop name this primitive accepts, in file-format spelling.
            pub const NAMES: &'static [&'static str] = &[
                $(stringify!($rfield),)*
                $(stringify!($ofield),)*
            ];
        }
    };
}

// ---------------------------------------------------------------------------
// Structural layer
// ---------------------------------------------------------------------------

props_struct! {
    /// `container` — one rectangle: layout, scroll and spacing are props, never
    /// wrapper nodes. `page` is the conventional root alias and shares this
    /// contract.
    pub struct ContainerProps {
        required {}
        optional {
            /// Main axis: `row | column | grid | stack`; default `column`.
            layout: Layout,
            /// Scroll of the box itself; default `none`.
            scroll: Scroll,
            /// Between children.
            gap: Token,
            /// Inside the box: one ref or 1-4.
            padding: Spacing,
            /// Outer spacing, margin-box semantics.
            margin: Spacing,
            /// Cross-axis alignment.
            align: Align,
            /// Main-axis distribution.
            justify: Justify,
            width: Size,
            height: Size,
            min_width: Measure,
            max_width: Measure,
            min_height: Measure,
            max_height: Measure,
            /// Only meaningful inside a `layout: "stack"` parent.
            position: StackPosition,
            /// Grid tracks; required in spirit when `layout: "grid"`.
            columns: Vec<GridTrack>,
            row_gap: Token,
            col_gap: Token,
        }
    }
}

props_struct! {
    /// `text` — leaf: a literal (or a bound `@...` ref) plus a type-scale token.
    pub struct TextProps {
        required {
            /// Literal, or a `@...` state ref through `bindings`.
            content: String,
        }
        optional {
            /// Typography scale, e.g. `$text.lg`.
            size: Token,
            width: Size,
            height: Size,
            min_width: Measure,
            max_width: Measure,
            min_height: Measure,
            max_height: Measure,
        }
    }
}

props_struct! {
    /// `image` — leaf: an asset id from the project asset registry.
    pub struct ImageProps {
        required {
            /// Asset id (bitmap or SVG), not a path.
            src: String,
        }
        optional {
            /// Object-fit; default `fill`.
            fit: ObjectFit,
            /// Local import cropping.
            crop: Rect,
            /// Local import focal point.
            position: Point,
            width: Size,
            height: Size,
            min_width: Measure,
            max_width: Measure,
            min_height: Measure,
            max_height: Measure,
        }
    }
}

props_struct! {
    /// `overlay` — box that escapes the flow: window-relative placement, focus
    /// trap, modal export (docs/ir-primitives.md, `overlay`).
    pub struct OverlayProps {
        required {}
        optional {
            /// Popover-style anchoring to a trigger node id.
            anchor: String,
            /// Esc / click-outside dismiss; default `true`.
            dismissible: bool,
            layout: Layout,
            scroll: Scroll,
            gap: Token,
            padding: Spacing,
            margin: Spacing,
            align: Align,
            justify: Justify,
            width: Size,
            height: Size,
            min_width: Measure,
            max_width: Measure,
            min_height: Measure,
            max_height: Measure,
            position: StackPosition,
            columns: Vec<GridTrack>,
            row_gap: Token,
            col_gap: Token,
        }
    }
}

// ---------------------------------------------------------------------------
// Interactive layer
// ---------------------------------------------------------------------------

props_struct! {
    /// `button` — box + press contract. `disabled` is the initial state; the
    /// `disabled` interaction state stays the styling layer.
    pub struct ButtonProps {
        required {}
        optional {
            /// Convenience text; children are free for custom composition.
            label: String,
            /// Typed look, mapped to theme tokens by the renderer.
            variant: ButtonVariant,
            disabled: bool,
            layout: Layout,
            scroll: Scroll,
            gap: Token,
            padding: Spacing,
            margin: Spacing,
            align: Align,
            justify: Justify,
            width: Size,
            height: Size,
            min_width: Measure,
            max_width: Measure,
            min_height: Measure,
            max_height: Measure,
            position: StackPosition,
            columns: Vec<GridTrack>,
            row_gap: Token,
            col_gap: Token,
        }
    }
}

props_struct! {
    /// `text_input` — leaf + text-engine contract (IME, cursor, clipboard).
    pub struct TextInputProps {
        required {}
        optional {
            /// Placeholder: a literal only.
            placeholder: String,
            /// Format validation + keyboard hint; default `text`.
            input_type: InputType,
            /// Maps to a textarea/editor class element; default `false`.
            multiline: bool,
            /// Optional Rhai validator returning bool; drives the `invalid` state.
            validator: FnName,
            /// Start read-only (the user cannot edit; the value still binds).
            readonly: bool,
            disabled: bool,
            width: Size,
            height: Size,
            min_width: Measure,
            max_width: Measure,
            min_height: Measure,
            max_height: Measure,
        }
    }
}

props_struct! {
    /// `select` — leaf + value-selection contract. The option list is the
    /// sibling `options` field, not a prop.
    pub struct SelectProps {
        required {}
        optional {
            placeholder: String,
            disabled: bool,
            width: Size,
            height: Size,
            min_width: Measure,
            max_width: Measure,
            min_height: Measure,
            max_height: Measure,
        }
    }
}

props_struct! {
    /// `checkbox` — box + toggle contract (two-way `checked` binding).
    pub struct CheckboxProps {
        required {}
        optional {
            /// Convenience text; visuals are free children.
            label: String,
            disabled: bool,
            layout: Layout,
            scroll: Scroll,
            gap: Token,
            padding: Spacing,
            margin: Spacing,
            align: Align,
            justify: Justify,
            width: Size,
            height: Size,
            min_width: Measure,
            max_width: Measure,
            min_height: Measure,
            max_height: Measure,
            position: StackPosition,
            columns: Vec<GridTrack>,
            row_gap: Token,
            col_gap: Token,
        }
    }
}

props_struct! {
    /// `radio` — box + group exclusivity: `group` and `value` are required, the
    /// group shares one two-way `value` binding (docs/ir-primitives.md).
    pub struct RadioProps {
        required {
            /// Exclusivity group (gpui-kit `RadioGroup`).
            group: String,
            /// Payload written into state when selected.
            value: String,
        }
        optional {
            disabled: bool,
            layout: Layout,
            scroll: Scroll,
            gap: Token,
            padding: Spacing,
            margin: Spacing,
            align: Align,
            justify: Justify,
            width: Size,
            height: Size,
            min_width: Measure,
            max_width: Measure,
            min_height: Measure,
            max_height: Measure,
            position: StackPosition,
            columns: Vec<GridTrack>,
            row_gap: Token,
            col_gap: Token,
        }
    }
}

props_struct! {
    /// `switch` — box + toggle contract (same shape as `checkbox`, different
    /// a11y role and export mapping).
    pub struct SwitchProps {
        required {}
        optional {
            label: String,
            disabled: bool,
            layout: Layout,
            scroll: Scroll,
            gap: Token,
            padding: Spacing,
            margin: Spacing,
            align: Align,
            justify: Justify,
            width: Size,
            height: Size,
            min_width: Measure,
            max_width: Measure,
            min_height: Measure,
            max_height: Measure,
            position: StackPosition,
            columns: Vec<GridTrack>,
            row_gap: Token,
            col_gap: Token,
        }
    }
}

props_struct! {
    /// `slider` — leaf + drag-quantization contract.
    pub struct SliderProps {
        required {}
        optional {
            /// Default 0.
            min: Number,
            /// Default 100.
            max: Number,
            /// Default 1.
            step: Number,
            disabled: bool,
            width: Size,
            height: Size,
            min_width: Measure,
            max_width: Measure,
            min_height: Measure,
            max_height: Measure,
        }
    }
}

// ---------------------------------------------------------------------------
// Lookup
// ---------------------------------------------------------------------------

/// Sizing props: accepted by every node, leaf or box.
pub const SIZING_PROPS: &[&str] = &[
    "width",
    "height",
    "min_width",
    "max_width",
    "min_height",
    "max_height",
];

/// Layout/scroll/spacing props: box primitives only.
pub const BOX_PROPS: &[&str] = &[
    "layout", "scroll", "gap", "padding", "margin", "align", "justify", "columns", "row_gap",
    "col_gap", "position",
];

/// True when the prop describes the node's own placement geometry rather than
/// its behaviour. Instance placement props of a component are checked against
/// this set (docs/ir-components.md).
pub fn is_geometry_prop(name: &str) -> bool {
    SIZING_PROPS.contains(&name) || BOX_PROPS.contains(&name)
}

/// Prop names the primitive accepts, read from its struct (single source of
/// truth: `NAMES` is generated next to the fields).
pub fn accepted_props(kind: NodeType) -> &'static [&'static str] {
    match kind {
        NodeType::Page | NodeType::Container => ContainerProps::NAMES,
        NodeType::Text => TextProps::NAMES,
        NodeType::Image => ImageProps::NAMES,
        NodeType::Overlay => OverlayProps::NAMES,
        NodeType::Button => ButtonProps::NAMES,
        NodeType::TextInput => TextInputProps::NAMES,
        NodeType::Select => SelectProps::NAMES,
        NodeType::Checkbox => CheckboxProps::NAMES,
        NodeType::Radio => RadioProps::NAMES,
        NodeType::Switch => SwitchProps::NAMES,
        NodeType::Slider => SliderProps::NAMES,
    }
}

/// Validate a primitive's `props` map against its struct.
///
/// Returns the serde message on failure (`unknown field ...`,
/// `invalid type ...`, `missing field ...`), empty on success.
pub fn check_props(
    kind: NodeType,
    props: &std::collections::BTreeMap<String, IrValue>,
) -> Result<(), String> {
    let value = IrValue::Map(props.clone());
    let checked: Result<(), crate::values::PropError> = match kind {
        NodeType::Page | NodeType::Container => value.to_typed::<ContainerProps>().map(|_| ()),
        NodeType::Text => value.to_typed::<TextProps>().map(|_| ()),
        NodeType::Image => value.to_typed::<ImageProps>().map(|_| ()),
        NodeType::Overlay => value.to_typed::<OverlayProps>().map(|_| ()),
        NodeType::Button => value.to_typed::<ButtonProps>().map(|_| ()),
        NodeType::TextInput => value.to_typed::<TextInputProps>().map(|_| ()),
        NodeType::Select => value.to_typed::<SelectProps>().map(|_| ()),
        NodeType::Checkbox => value.to_typed::<CheckboxProps>().map(|_| ()),
        NodeType::Radio => value.to_typed::<RadioProps>().map(|_| ()),
        NodeType::Switch => value.to_typed::<SwitchProps>().map(|_| ()),
        NodeType::Slider => value.to_typed::<SliderProps>().map(|_| ()),
    };
    checked.map_err(|e| e.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::values::IrValue;
    use std::collections::BTreeMap;

    fn props(ron: &str) -> BTreeMap<String, IrValue> {
        crate::ron_parse(ron).unwrap()
    }

    #[test]
    fn container_accepts_the_whole_box_set() {
        // Values taken from the shapes the examples use.
        let map = props(
            r#"{
                "layout": "grid",
                "scroll": "vertical",
                "gap": "$space.2",
                "padding": [ "$space.1", "$space.2" ],
                "margin": "$space.3",
                "align": "center",
                "justify": "between",
                "width": ( mode: "fill" ),
                "height": ( mode: "fixed", value: 120 ),
                "min_width": 40,
                "max_width": "$size.max",
                "min_height": 10,
                "max_height": "$size.max",
            }"#,
        );
        let typed = container_props_parse(&map);
        assert_eq!(typed.layout, Some(Layout::Grid));
        assert_eq!(typed.scroll, Some(Scroll::Vertical));
        assert_eq!(typed.align, Some(Align::Center));
        assert_eq!(typed.justify, Some(Justify::Between));
        assert!(matches!(typed.padding, Some(Spacing::Edges(ref v)) if v.len() == 2));
        assert!(matches!(typed.width, Some(Size::Sizing(Sizing::Fill))));
        assert!(matches!(
            typed.height,
            Some(Size::Sizing(Sizing::Fixed {
                value: Number::Int(120)
            }))
        ));
        assert_eq!(typed.min_width, Some(Measure::Number(Number::Int(40))));
        assert!(matches!(typed.max_width, Some(Measure::Token(_))));
        assert_eq!(typed.columns, None);
    }

    fn container_props_parse(map: &BTreeMap<String, IrValue>) -> ContainerProps {
        IrValue::Map(map.clone()).to_typed().unwrap()
    }

    #[test]
    fn grid_tracks_parse_three_forms() {
        let map = props(
            r#"{
                "layout": "grid",
                "columns": [
                    ( track: "fill" ),
                    ( track: "fixed", value: 120 ),
                    ( track: "adaptive", min: 140 ),
                ],
                "row_gap": "$space.3",
                "col_gap": "$space.3",
            }"#,
        );
        let typed = container_props_parse(&map);
        let tracks = typed.columns.unwrap();
        assert_eq!(tracks.len(), 3);
        assert_eq!(tracks[0], GridTrack::Fill);
        assert_eq!(
            tracks[1],
            GridTrack::Fixed {
                value: Number::Int(120)
            }
        );
        assert_eq!(
            tracks[2],
            GridTrack::Adaptive {
                min: Number::Int(140)
            }
        );
    }

    #[test]
    fn text_requires_content_and_accepts_sizing() {
        let error = check_props(NodeType::Text, &props(r#"{ "size": "$text.lg" }"#)).unwrap_err();
        assert!(error.contains("missing field `content`"), "got: {error}");

        check_props(
            NodeType::Text,
            &props(
                r#"{ "content": "Welcome back", "size": "$text.lg", "width": ( mode: "fill" ) }"#,
            ),
        )
        .unwrap();

        let error = check_props(
            NodeType::Text,
            &props(r#"{ "content": "x", "label": "y" }"#),
        )
        .unwrap_err();
        assert!(error.contains("unknown field `label`"), "got: {error}");
    }

    #[test]
    fn image_requires_src_and_types_its_fit() {
        let error = check_props(NodeType::Image, &props(r#"{ "fit": "cover" }"#)).unwrap_err();
        assert!(error.contains("missing field `src`"), "got: {error}");

        check_props(
            NodeType::Image,
            &props(
                r#"{ "src": "@c.flag", "fit": "cover",
                     "width": ( mode: "fixed", value: 20 ),
                     "height": ( mode: "fixed", value: 14 ) }"#,
            ),
        )
        .unwrap();

        let error = check_props(
            NodeType::Image,
            &props(r#"{ "src": "logo", "fit": "stretch" }"#),
        )
        .unwrap_err();
        assert!(error.contains("unknown variant"), "got: {error}");
    }

    #[test]
    fn token_refs_are_prefix_checked() {
        let error =
            check_props(NodeType::Container, &props(r#"{ "gap": "space.2" }"#)).unwrap_err();
        assert!(error.contains("token reference"), "got: {error}");

        // 5 refs exceed the 1-4 shorthand.
        let error = check_props(
            NodeType::Container,
            &props(r#"{ "padding": [ "$a.1", "$a.1", "$a.1", "$a.1", "$a.1" ] }"#),
        )
        .unwrap_err();
        assert!(error.contains("1-4 token references"), "got: {error}");
    }

    #[test]
    fn radio_requires_group_and_value() {
        let error = check_props(NodeType::Radio, &props(r#"{ "group": "plan" }"#)).unwrap_err();
        assert!(error.contains("missing field `value`"), "got: {error}");

        check_props(
            NodeType::Radio,
            &props(r#"{ "group": "@props.group", "value": "@props.value", "layout": "row" }"#),
        )
        .unwrap();
    }

    #[test]
    fn interactive_props_type_their_own_fields() {
        check_props(
            NodeType::TextInput,
            &props(
                r#"{ "placeholder": "Email", "input_type": "email", "multiline": false,
                     "validator": "fn:is_email", "readonly": true }"#,
            ),
        )
        .unwrap();

        // `validator` must be a `fn:` ref.
        let error = check_props(
            NodeType::TextInput,
            &props(r#"{ "validator": "is_email" }"#),
        )
        .unwrap_err();
        assert!(error.contains("function reference"), "got: {error}");

        check_props(
            NodeType::Button,
            &props(r#"{ "label": "Save", "variant": "primary", "disabled": true }"#),
        )
        .unwrap();
        check_props(
            NodeType::Slider,
            &props(r#"{ "min": 0, "max": 100, "step": 1 }"#),
        )
        .unwrap();

        // `layout` is not a leaf prop.
        let error = check_props(NodeType::Slider, &props(r#"{ "layout": "row" }"#)).unwrap_err();
        assert!(error.contains("unknown field `layout`"), "got: {error}");
    }

    #[test]
    fn accepted_names_match_the_structs() {
        // Every primitive's accepted list must deserialize a map built from it,
        // with a value of the right kind per name: this catches drift between
        // the field list and the struct.
        for kind in [
            NodeType::Page,
            NodeType::Container,
            NodeType::Text,
            NodeType::Image,
            NodeType::Overlay,
            NodeType::Button,
            NodeType::TextInput,
            NodeType::Select,
            NodeType::Checkbox,
            NodeType::Radio,
            NodeType::Switch,
            NodeType::Slider,
        ] {
            let mut map = BTreeMap::new();
            for name in accepted_props(kind) {
                map.insert((*name).to_string(), sample_value(kind, name));
            }
            // `content` and `src` are the only required string props; radio's
            // pair is covered by `sample_value` for group/value.
            check_props(kind, &map).unwrap_or_else(|e| panic!("{kind:?}: {e}"));
        }
    }

    /// A value of the right kind for each prop name (shapes from the fixtures).
    fn sample_value(kind: NodeType, name: &str) -> IrValue {
        let ron = match name {
            "layout" => "\"column\"",
            "scroll" => "\"none\"",
            "align" => "\"center\"",
            "justify" => "\"between\"",
            "gap" | "row_gap" | "col_gap" | "padding" | "margin" => "\"$space.2\"",
            "width" | "height" => "( mode: \"fill\" )",
            "min_width" | "max_width" | "min_height" | "max_height" => "10",
            // `position` is a stack anchor on boxes and a focal point on images.
            "position" if kind == NodeType::Image => "( x: 0, y: 0 )",
            "position" => "( anchor: \"trigger\" )",
            "columns" => "[ ( track: \"fill\" ) ]",
            "content" => "\"text\"",
            "size" => "\"$text.lg\"",
            "src" => "\"logo\"",
            "fit" => "\"cover\"",
            "crop" => "( x: 0, y: 0, width: 10, height: 10 )",
            "anchor" => "\"trigger\"",
            "dismissible" => "true",
            "label" => "\"Label\"",
            "variant" => "\"primary\"",
            "disabled" => "false",
            "placeholder" => "\"Placeholder\"",
            "input_type" => "\"email\"",
            "multiline" => "false",
            "validator" => "\"fn:check\"",
            "readonly" => "false",
            "group" => "\"plan\"",
            "value" => "\"free\"",
            "min" => "0",
            "max" => "100",
            "step" => "1",
            other => panic!("no sample value for `{other}`"),
        };
        crate::ron_parse(ron).unwrap()
    }

    #[test]
    fn geometry_set_is_sizing_plus_box() {
        assert!(is_geometry_prop("width"));
        assert!(is_geometry_prop("margin"));
        assert!(is_geometry_prop("columns"));
        assert!(!is_geometry_prop("content"));
        assert!(!is_geometry_prop("group"));

        // A leaf takes sizing only; a box takes both.
        assert!(accepted_props(NodeType::Slider).contains(&"width"));
        assert!(!accepted_props(NodeType::Slider).contains(&"margin"));
        assert!(accepted_props(NodeType::Container).contains(&"margin"));
        // page shares the container contract.
        assert_eq!(
            accepted_props(NodeType::Page),
            accepted_props(NodeType::Container)
        );
    }

    #[test]
    fn object_fit_uses_the_documented_scale_down_spelling() {
        let v: IrValue = crate::ron_parse("\"scale-down\"").unwrap();
        assert_eq!(v.to_typed::<ObjectFit>().unwrap(), ObjectFit::ScaleDown);
        let err = crate::ron_parse::<IrValue>("\"scale_down\"").unwrap();
        assert!(err.to_typed::<ObjectFit>().is_err());
    }

    #[test]
    fn stacking_position_parses_anchor_and_offset() {
        let map = props(r#"{ "position": ( anchor: "trigger", offset: ( x: 8, y: 4 ) ) }"#);
        let typed = container_props_parse(&map);
        let position = typed.position.unwrap();
        assert_eq!(position.anchor, "trigger");
        assert_eq!(
            position.offset,
            Some(crate::values::Position { x: 8, y: 4 })
        );
    }

    #[test]
    fn token_and_spacing_accessors_report_the_refs() {
        // Token::as_str: the reference as written in the file.
        let token = Token::parse("$space.2").unwrap();
        assert_eq!(token.as_str(), "$space.2");
        assert!(Token::parse("space.2").is_err());

        // Spacing::refs: the references in declaration order, both forms.
        let one: Spacing = crate::ron_parse("\"$space.1\"").unwrap();
        assert_eq!(one.refs(), &[Token::parse("$space.1").unwrap()]);
        let edges: Spacing = crate::ron_parse(r#"["$space.1", "$space.2"]"#).unwrap();
        assert_eq!(edges.refs().len(), 2);
        assert_eq!(edges.refs()[1].as_str(), "$space.2");
    }
}
