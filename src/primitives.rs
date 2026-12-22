//! Primitive prop storage: one typed struct per primitive, all fields optional
//! except the documented required ones, plus the value types those fields use.
//!
//! JSON is the only format (docs/ir.md Formats). A primitive node stores its
//! props as [`Props::Primitive`], externally tagged by the primitive name
//! (`"props": {"button": {"label": "Save"}}`); a component instance stores a
//! free map ([`Props::Component`]) validated against the component's
//! `props_schema`. Every struct derives [`schemars::JsonSchema`], so the
//! combined schema (`schemas/ir.schema.json`, `proto schema`) documents every
//! prop as an optional property of its primitive's struct — one `$defs`
//! entry per struct, so each is independently addressable.
//!
//! Inside a component body a prop value may be a hole (`@props.x`) instead of
//! a literal, and any prop may be a runtime ref (`@g.title`, `@form.email`),
//! so fields are [`Prop<T>`]: a typed value, a hole, or a ref. Serialization
//! is transparent, the JSON shape is unchanged by the wrapper.
//!
//! Reference: prop tables in docs/ir-primitives.md §2, geometry in
//! docs/ir-styles.md §1, bindings/states in docs/ir-data-events.md.
//!
//! Model notes (documented there, decided with the fixtures):
//!
//! - **Sizing is every node's**: `width`, `height`, `min/max_width/height` are
//!   accepted by leaves too — a `select`, `slider`, `text_input` or `image`
//!   has to declare its own size somewhere, and `style` holds no geometry.
//! - **Grid child placement is every node's too**: `span` (`[col, row]`,
//!   1-based, null/omitted = auto per axis) is accepted by leaves — a grid
//!   child can be a leaf — and is only valid inside a `layout: "grid"`
//!   parent (enforced at validation). Its null elements are why the field
//!   deserializes through [`de_grid_span_prop`] instead of the derived
//!   [`Prop<T>`] read (`IrValue` has no null variant). The placement
//!   algorithm itself is [`assign_grid_cells`].
//! - Layout/scroll/spacing (`layout`, `scroll`, `gap`, `padding`, `margin`,
//!   `align`, `justify`, grid) stay box-only.
//! - **`disabled`/`readonly` are data, not paint**: a control can start
//!   disabled/read-only; the `disabled` interaction state stays the styling
//!   layer.
//!
//! Out of scope here (see [`mod@crate::validate`]): token refs (`$...`) are only
//! shape-checked, never resolved (needs the DTCG reader, pipeline step 6).

use crate::node::NodeType;
use crate::values::{FnRef, IrValue, Prop, TokenRef};
use schemars::{JsonSchema, Schema, SchemaGenerator};
use serde::de::{self, Deserializer, SeqAccess, Visitor};
use serde::ser::SerializeSeq;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt;

// ---------------------------------------------------------------------------
// Value types
// ---------------------------------------------------------------------------

/// A DTCG token reference (`$group.name`). The prefix is checked at parse; the
/// reference itself is resolved in pipeline step 6.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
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

/// A named Rhai function reference (`fn:name`), used by `text_input.validator`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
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

/// Integer or float literal. JSON writes whole numbers bare (`"max": 100`),
/// so both shapes are accepted.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Number {
    Int(i64),
    Float(f64),
}

/// Own sizing: `{ "mode": "fixed", "value": 20 }`, `{ "mode": "fill" }`,
/// `{ "mode": "hug" }` (docs/ir-styles.md §1).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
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
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum Size {
    Token(Token),
    Sizing(Sizing),
}

/// `min/max_width/height`: a token ref or a literal number.
#[derive(Debug, Clone, PartialEq, JsonSchema)]
#[schemars(untagged)]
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
#[derive(Debug, Clone, PartialEq, JsonSchema)]
#[schemars(untagged)]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    Row,
    Column,
    Grid,
    Stack,
}

/// Scroll behaviour of a box; the canvas draws the scrollbar itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Scroll {
    None,
    Vertical,
    Horizontal,
    Both,
}

/// Cross-axis alignment of a box's children.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Align {
    Start,
    Center,
    End,
    Stretch,
}

/// Main-axis distribution of a box's children.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Justify {
    Start,
    Center,
    End,
    Between,
    Around,
}

/// One grid track: `{ "track": "fill" }`, `{ "track": "fixed", "value": 120 }`,
/// `{ "track": "adaptive", "min": 140 }`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "track", rename_all = "snake_case")]
pub enum GridTrack {
    Fixed { value: Number },
    Fill,
    Adaptive { min: Number },
}

/// Explicit grid cell placement of a child inside a `layout: "grid"` parent
/// (docs/ir-primitives.md, `container` — "Grid child placement"): written
/// `span: [col, row]`, both **1-based**; a `null` or omitted element is auto
/// for that axis (`[2, 1]` places the child in column 2, row 1; `[null, 2]`
/// auto-places the column and fixes row 2).
///
/// The null elements are the reason this type carries manual `Deserialize` /
/// `Serialize` / `JsonSchema` impls and why the prop field deserializes
/// through [`de_grid_span_prop`] instead of the derived [`Prop<T>`] read:
/// [`IrValue`] has no null variant, so the derived read (which buffers through
/// `IrValue`) cannot represent `[null, 2]`. Ref/hole-carried spans therefore
/// resolve only the omitted-element form at render time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GridSpan {
    /// 1-based column; `None` auto-places the column.
    pub col: Option<u32>,
    /// 1-based row; `None` auto-places the row.
    pub row: Option<u32>,
}

/// One `span` array element: a 1-based positive integer, or null (auto).
/// Parse-enforced here so every other layer can rely on 1-based values.
struct SpanAxis(Option<u32>);

impl<'de> Deserialize<'de> for SpanAxis {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct AxisVisitor;

        impl Visitor<'_> for AxisVisitor {
            type Value = SpanAxis;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a 1-based positive integer or null")
            }

            fn visit_unit<E: de::Error>(self) -> Result<SpanAxis, E> {
                Ok(SpanAxis(None))
            }

            fn visit_none<E: de::Error>(self) -> Result<SpanAxis, E> {
                Ok(SpanAxis(None))
            }

            fn visit_i64<E: de::Error>(self, value: i64) -> Result<SpanAxis, E> {
                if value >= 1 && value <= u32::MAX as i64 {
                    Ok(SpanAxis(Some(value as u32)))
                } else {
                    Err(E::custom(format!(
                        "span indices are 1-based positive integers, found {value}"
                    )))
                }
            }

            fn visit_u64<E: de::Error>(self, value: u64) -> Result<SpanAxis, E> {
                if value >= 1 && value <= u32::MAX as u64 {
                    Ok(SpanAxis(Some(value as u32)))
                } else {
                    Err(E::custom(format!(
                        "span indices are 1-based positive integers, found {value}"
                    )))
                }
            }

            fn visit_f64<E: de::Error>(self, value: f64) -> Result<SpanAxis, E> {
                Err(E::custom(format!(
                    "span indices are integers, found float {value}"
                )))
            }

            fn visit_str<E: de::Error>(self, value: &str) -> Result<SpanAxis, E> {
                Err(E::custom(format!(
                    "span indices are integers or null, found string `{value}`"
                )))
            }

            fn visit_bool<E: de::Error>(self, value: bool) -> Result<SpanAxis, E> {
                Err(E::custom(format!(
                    "span indices are integers or null, found bool {value}"
                )))
            }
        }

        deserializer.deserialize_any(AxisVisitor)
    }
}

/// Read the `[col, row]` array content of a span from an open sequence: 1-2
/// elements, a missing trailing element meaning auto for that axis.
fn read_span_seq<'de, A: SeqAccess<'de>>(mut seq: A) -> Result<GridSpan, A::Error> {
    let col = match seq.next_element::<SpanAxis>()? {
        Some(axis) => axis.0,
        None => {
            return Err(de::Error::custom(
                "expected a [col, row] array with 1-2 elements, found an empty array",
            ));
        }
    };
    let row = match seq.next_element::<SpanAxis>()? {
        Some(axis) => axis.0,
        None => None,
    };
    if seq.next_element::<SpanAxis>()?.is_some() {
        return Err(de::Error::custom(
            "expected a [col, row] array with at most 2 elements",
        ));
    }
    Ok(GridSpan { col, row })
}

impl<'de> Deserialize<'de> for GridSpan {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct SpanVisitor;

        impl<'de> Visitor<'de> for SpanVisitor {
            type Value = GridSpan;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a [col, row] array of 1-based integers (either may be null)")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<GridSpan, A::Error> {
                read_span_seq(seq)
            }
        }

        deserializer.deserialize_any(SpanVisitor)
    }
}

impl Serialize for GridSpan {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        // Always the two-element form: a trailing auto is written as an
        // explicit null, so the serialized shape matches the documented
        // `[col, row]` pair and round-trips identically.
        let mut seq = serializer.serialize_seq(Some(2))?;
        seq.serialize_element(&self.col)?;
        seq.serialize_element(&self.row)?;
        seq.end()
    }
}

impl JsonSchema for GridSpan {
    fn schema_name() -> Cow<'static, str> {
        Cow::Borrowed("GridSpan")
    }

    fn json_schema(_generator: &mut SchemaGenerator) -> Schema {
        schemars::json_schema!({
            "description": "Explicit grid cell placement `[col, row]` (1-based); a null or omitted element is auto for that axis. Only valid inside a `layout: \"grid\"` parent.",
            "type": "array",
            "items": { "type": ["integer", "null"], "minimum": 1 },
            "minItems": 1,
            "maxItems": 2
        })
    }
}

/// Field deserializer of the `span` prop (`Option<Prop<GridSpan>>`): the
/// derived [`Prop<T>`] read buffers through [`IrValue"], which has no null
/// variant — the documented `[null, 2]` shape would not parse. This read
/// goes straight to the deserializer instead: arrays read as the typed
/// value (null elements allowed), strings keep the hole/ref meaning, and
/// every other shape (including a whole-prop null) is a parse error.
pub fn de_grid_span_prop<'de, D>(deserializer: D) -> Result<Option<Prop<GridSpan>>, D::Error>
where
    D: Deserializer<'de>,
{
    struct SpanPropVisitor;

    impl<'de> Visitor<'de> for SpanPropVisitor {
        type Value = Option<Prop<GridSpan>>;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a [col, row] array of 1-based integers (either may be null), or an `@...` reference")
        }

        fn visit_str<E: de::Error>(self, value: &str) -> Result<Self::Value, E> {
            if value.starts_with("@props.") || value.starts_with("@events.") {
                Ok(Some(Prop::Hole(value.to_string())))
            } else if value.len() > 1 && value.starts_with('@') {
                Ok(Some(Prop::Ref(value.to_string())))
            } else {
                Err(E::custom(format!(
                    "expected a [col, row] array or an `@...` reference, found string `{value}`"
                )))
            }
        }

        fn visit_string<E: de::Error>(self, value: String) -> Result<Self::Value, E> {
            self.visit_str(&value)
        }

        fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
            read_span_seq(seq).map(|span| Some(Prop::Value(span)))
        }

        fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
            Err(E::custom("expected a [col, row] array, found null"))
        }
    }

    deserializer.deserialize_any(SpanPropVisitor)
}

/// One assigned grid cell: 0-based (row, column) inside the grid's
/// declaration-authoritative track list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GridCell {
    /// 0-based row.
    pub row: usize,
    /// 0-based column.
    pub col: usize,
}

/// Why a child's explicit `span` could not be honored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GridRejectionReason {
    /// The declared column exceeds the grid's declared track count.
    ColumnOutOfRange,
    /// Another child's explicit span already claimed the cell.
    CellAlreadyClaimed,
    /// The declared row is already fully occupied.
    RowFull,
}

/// One child whose `span` could not be honored. Load validation rejects
/// these documents as hard errors; the renderer stays total and diagnoses
/// plus auto-places them (reachable only through spans validation cannot
/// see — holes/refs resolved at render time).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GridRejection {
    /// Index into the input span list.
    pub child: usize,
    /// Why the span could not be honored.
    pub reason: GridRejectionReason,
}

/// The result of assigning grid cells: one cell per input child, plus the
/// rejections.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GridAssignment {
    /// One cell per input child, in input order.
    pub cells: Vec<GridCell>,
    /// The children whose explicit span could not be honored.
    pub rejected: Vec<GridRejection>,
}

/// Assign every child of a declaration-authoritative grid to a concrete
/// cell (docs/ir-primitives.md, `container` — "Grid child placement").
///
/// Placement runs in three passes so explicit claims always win over auto
/// flow, regardless of source order:
///
/// 1. **fully explicit** spans (both axes fixed) claim their declared cell,
///    in source order — an out-of-range column or an already-claimed cell
///    is a rejection;
/// 2. **partial** spans (exactly one axis fixed) take the first free cell
///    satisfying their fixed axis, in source order (column-fixed: the
///    earliest row with that column free; row-fixed: the first free column
///    in that row — a full row is a rejection);
/// 3. every still-unplaced child (auto spans, and rejections defensively)
///    takes the first free cell in row-major order.
///
/// Rows are implicit and unbounded: placement extends the grid downward, so
/// auto flow never runs out of cells. `column_count` clamps to at least 1
/// (a grid always renders at least one column); span indices are 1-based by
/// construction (parse-enforced), a hand-built `0` saturates to the first
/// track. The function is total: every input child receives exactly one
/// cell and no two children share a cell.
pub fn assign_grid_cells(spans: &[Option<GridSpan>], column_count: usize) -> GridAssignment {
    let column_count = column_count.max(1);
    let mut occupied: std::collections::HashSet<(usize, usize)> = std::collections::HashSet::new();
    let mut cells: Vec<Option<GridCell>> = vec![None; spans.len()];
    let mut rejected: Vec<GridRejection> = Vec::new();

    // Pass 1: fully explicit spans claim their declared cell.
    for (i, span) in spans.iter().enumerate() {
        let Some(GridSpan {
            col: Some(col),
            row: Some(row),
        }) = span
        else {
            continue;
        };
        let (c, r) = (
            (*col as usize).saturating_sub(1),
            (*row as usize).saturating_sub(1),
        );
        if c >= column_count {
            rejected.push(GridRejection {
                child: i,
                reason: GridRejectionReason::ColumnOutOfRange,
            });
            continue;
        }
        if occupied.contains(&(r, c)) {
            rejected.push(GridRejection {
                child: i,
                reason: GridRejectionReason::CellAlreadyClaimed,
            });
            continue;
        }
        occupied.insert((r, c));
        cells[i] = Some(GridCell { row: r, col: c });
    }

    // Pass 2: partial spans take the first free cell satisfying the fixed axis.
    for (i, span) in spans.iter().enumerate() {
        if cells[i].is_some() {
            continue;
        }
        let Some(span) = span else { continue };
        match (span.col, span.row) {
            (Some(col), None) => {
                let c = (col as usize).saturating_sub(1);
                if c >= column_count {
                    rejected.push(GridRejection {
                        child: i,
                        reason: GridRejectionReason::ColumnOutOfRange,
                    });
                    continue;
                }
                let mut r = 0;
                while occupied.contains(&(r, c)) {
                    r += 1;
                }
                occupied.insert((r, c));
                cells[i] = Some(GridCell { row: r, col: c });
            }
            (None, Some(row)) => {
                let r = (row as usize).saturating_sub(1);
                match (0..column_count).find(|&c| !occupied.contains(&(r, c))) {
                    Some(c) => {
                        occupied.insert((r, c));
                        cells[i] = Some(GridCell { row: r, col: c });
                    }
                    None => rejected.push(GridRejection {
                        child: i,
                        reason: GridRejectionReason::RowFull,
                    }),
                }
            }
            // Fully explicit (pass 1, possibly rejected) and fully auto
            // (pass 3) spans skip this pass.
            _ => {}
        }
    }

    // Pass 3: auto flow in row-major order (plus the defensive placement of
    // rejected children, so every child receives exactly one cell).
    for cell in cells.iter_mut() {
        if cell.is_some() {
            continue;
        }
        let mut r = 0;
        let (row, col) = loop {
            let mut placed = None;
            for c in 0..column_count {
                if !occupied.contains(&(r, c)) {
                    placed = Some(c);
                    break;
                }
            }
            if let Some(c) = placed {
                break (r, c);
            }
            r += 1;
        };
        occupied.insert((row, col));
        *cell = Some(GridCell { row, col });
    }

    GridAssignment {
        cells: cells
            .into_iter()
            .map(|cell| cell.expect("pass 3 assigns every child a cell"))
            .collect(),
        rejected,
    }
}

/// `position` of a child inside a `layout: "stack"` box: an optional anchor
/// plus an optional pixel offset. `anchor: None` means the default center
/// anchor (docs/ir-primitives.md, `container`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StackPosition {
    /// Anchor node id; `None` means the default center anchor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<String>,
    /// Optional pixel offset from the anchor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<crate::values::Position>,
}

/// Object-fit of an `image`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum InputType {
    Text,
    Email,
    Password,
    Number,
    Search,
}

/// Typed look of a `button`; never a class (docs/ir-styles.md §2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ButtonVariant {
    Primary,
    Secondary,
    Ghost,
}

/// Wrapping mode of a `text` node (`text.wrap`; docs/ir-primitives.md,
/// `text`). `wrap` soft-wraps at the available width (the default);
/// `nowrap` never soft-wraps — the text measures and reports its full
/// unwrapped width (so an enclosing horizontal scroller gets a positive
/// scroll range) and paints one line per explicit newline, overflowing
/// instead of wrapping.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TextWrap {
    Wrap,
    Nowrap,
}

/// Local cropping rectangle of an imported `image`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Rect {
    /// Left edge, in pixels.
    pub x: Number,
    /// Top edge, in pixels.
    pub y: Number,
    /// Width, in pixels.
    pub width: Number,
    /// Height, in pixels.
    pub height: Number,
}

/// Focal point of an `image` (`image.position`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Point {
    /// Horizontal focal coordinate.
    pub x: Number,
    /// Vertical focal coordinate.
    pub y: Number,
}

// ---------------------------------------------------------------------------
// Prop structs
// ---------------------------------------------------------------------------

/// Define a prop struct plus the generated name/hole/default helpers.
///
/// Every field holds a [`Prop<T>`]: required fields are plain `Prop<T>`
/// (absence is a serde `missing field` error), optional ones are
/// `Option<Prop<T>>` (default `None`, omitted when serializing) — every used
/// prop is an optional property in the schema.
///
/// The `optional` section mixes three entry kinds:
///
/// - a plain field: `name: Type,` (doc comments allowed);
/// - a field with a documented default: `name: Type = <expr> => <method>,`
///   which also generates `pub fn <method>(&self) -> Option<Type>` with
///   semantics `Some(value)` for a literal, `Some(<expr>)` when the field is
///   absent, `None` when it holds an unresolved hole or ref. Stable
///   `macro_rules` cannot concatenate idents, so the accessor name (always
///   `<field>_or_default`) is written in the annotation;
/// - a shared-block marker: `sizing` (the six sizing fields, accepted by
///   every node), `box` (the layout/scroll/spacing block, box primitives
///   only) or `grid_child` (the explicit grid cell placement field,
///   accepted by every node). Each block is written once, here, and expands
///   in both the struct and every generated helper (NAMES, REQUIRED,
///   is_empty, names, holes, default accessors). No serde flatten: it is
///   incompatible with `deny_unknown_fields`.
macro_rules! props_struct {
    // Entry point: hand the optional section to the muncher, which
    // normalizes every entry to `( $(#[$meta])* field : Type ; tail )`
    // where `tail` is `none` or `<method> ; <default expr>`.
    //
    // Struct-level metas travel unwrapped (`$(#[$meta])* $name ...`): a
    // captured `meta` fragment cannot be round-tripped inside a bracket
    // group, so every rule matches them as `$(#[$meta:meta])*` again.
    (
        $(#[$meta:meta])*
        pub struct $name:ident {
            required { $( $(#[$rmeta:meta])* $rfield:ident : $rty:ty ),* $(,)? }
            optional { $($rest:tt)* }
        }
    ) => {
        props_struct! {
            @munch
            $(#[$meta])*
            $name
            [ $( $(#[$rmeta])* $rfield : $rty ),* ]
            []
            $($rest)*
        }
    };

    // -- muncher ----------------------------------------------------------

    (@munch $(#[$meta:meta])* $name:ident [$($required:tt)*] [$($optional:tt)*]) => {
        props_struct! { @generate $(#[$meta])* $name [$($required)*] [$($optional)*] }
    };

    (@munch $(#[$meta:meta])* $name:ident [$($required:tt)*] [$($optional:tt)*] sizing , $($rest:tt)*) => {
        props_struct! { @munch $(#[$meta])* $name [$($required)*] [
            $($optional)*
            (#[doc = "Own width: a sizing composite (mode fixed/fill/hug) or a $size.* token ref."] width: Size; none)
            (#[doc = "Own height: a sizing composite (mode fixed/fill/hug) or a $size.* token ref."] height: Size; none)
            (#[doc = "Minimum width: a token ref or a literal number."] min_width: Measure; none)
            (#[doc = "Maximum width: a token ref or a literal number."] max_width: Measure; none)
            (#[doc = "Minimum height: a token ref or a literal number."] min_height: Measure; none)
            (#[doc = "Maximum height: a token ref or a literal number."] max_height: Measure; none)
        ] $($rest)* }
    };
    (@munch $(#[$meta:meta])* $name:ident [$($required:tt)*] [$($optional:tt)*] sizing) => {
        props_struct! { @munch $(#[$meta])* $name [$($required)*] [
            $($optional)*
            (#[doc = "Own width: a sizing composite (mode fixed/fill/hug) or a $size.* token ref."] width: Size; none)
            (#[doc = "Own height: a sizing composite (mode fixed/fill/hug) or a $size.* token ref."] height: Size; none)
            (#[doc = "Minimum width: a token ref or a literal number."] min_width: Measure; none)
            (#[doc = "Maximum width: a token ref or a literal number."] max_width: Measure; none)
            (#[doc = "Minimum height: a token ref or a literal number."] min_height: Measure; none)
            (#[doc = "Maximum height: a token ref or a literal number."] max_height: Measure; none)
        ] }
    };

    (@munch $(#[$meta:meta])* $name:ident [$($required:tt)*] [$($optional:tt)*] box , $($rest:tt)*) => {
        props_struct! { @munch $(#[$meta])* $name [$($required)*] [
            $($optional)*
            (#[doc = "Main axis: row, column, grid or stack; default column."] layout: Layout; layout_or_default; Layout::Column)
            (#[doc = "Scroll of the box itself; default none."] scroll: Scroll; scroll_or_default; Scroll::None)
            (#[doc = "Spacing between children."] gap: Token; none)
            (#[doc = "Inside spacing: one token ref or 1-4 (top/right/bottom/left)."] padding: Spacing; none)
            (#[doc = "Outer spacing, margin-box semantics."] margin: Spacing; none)
            (#[doc = "Cross-axis alignment of children."] align: Align; none)
            (#[doc = "Main-axis distribution of children."] justify: Justify; none)
            (#[doc = "Placement inside a layout: stack parent."] position: StackPosition; none)
            (#[doc = "Grid tracks; required in spirit when layout is grid."] columns: Vec<GridTrack>; none)
            (#[doc = "Grid row gap."] row_gap: Token; none)
            (#[doc = "Grid column gap."] col_gap: Token; none)
            (#[doc = "Wrap children onto multiple lines or columns; default false."] wrap: bool; wrap_or_default; false)
        ] $($rest)* }
    };
    (@munch $(#[$meta:meta])* $name:ident [$($required:tt)*] [$($optional:tt)*] box) => {
        props_struct! { @munch $(#[$meta])* $name [$($required)*] [
            $($optional)*
            (#[doc = "Main axis: row, column, grid or stack; default column."] layout: Layout; layout_or_default; Layout::Column)
            (#[doc = "Scroll of the box itself; default none."] scroll: Scroll; scroll_or_default; Scroll::None)
            (#[doc = "Spacing between children."] gap: Token; none)
            (#[doc = "Inside spacing: one token ref or 1-4 (top/right/bottom/left)."] padding: Spacing; none)
            (#[doc = "Outer spacing, margin-box semantics."] margin: Spacing; none)
            (#[doc = "Cross-axis alignment of children."] align: Align; none)
            (#[doc = "Main-axis distribution of children."] justify: Justify; none)
            (#[doc = "Placement inside a layout: stack parent."] position: StackPosition; none)
            (#[doc = "Grid tracks; required in spirit when layout is grid."] columns: Vec<GridTrack>; none)
            (#[doc = "Grid row gap."] row_gap: Token; none)
            (#[doc = "Grid column gap."] col_gap: Token; none)
            (#[doc = "Wrap children onto multiple lines or columns; default false."] wrap: bool; wrap_or_default; false)
        ] }
    };

    // The explicit grid cell placement field, accepted by EVERY node (a grid
    // child can be a leaf): `span: [col, row]`, 1-based, null/omitted = auto
    // for that axis; only valid inside a `layout: "grid"` parent (enforced at
    // validation). The field deserializes through `de_grid_span_prop` because
    // the derived `Prop<T>` read buffers through `IrValue`, which cannot
    // represent the shape's null elements.
    (@munch $(#[$meta:meta])* $name:ident [$($required:tt)*] [$($optional:tt)*] grid_child , $($rest:tt)*) => {
        props_struct! { @munch $(#[$meta])* $name [$($required)*] [
            $($optional)*
            (#[doc = "Explicit grid cell placement `[col, row]` (1-based; null/omitted = auto for that axis); only valid inside a `layout: \"grid\"` parent."]
             #[serde(deserialize_with = "crate::primitives::de_grid_span_prop")]
             span: GridSpan; none)
        ] $($rest)* }
    };
    (@munch $(#[$meta:meta])* $name:ident [$($required:tt)*] [$($optional:tt)*] grid_child) => {
        props_struct! { @munch $(#[$meta])* $name [$($required)*] [
            $($optional)*
            (#[doc = "Explicit grid cell placement `[col, row]` (1-based; null/omitted = auto for that axis); only valid inside a `layout: \"grid\"` parent."]
             #[serde(deserialize_with = "crate::primitives::de_grid_span_prop")]
             span: GridSpan; none)
        ] }
    };

    (@munch $(#[$meta:meta])* $name:ident [$($required:tt)*] [$($optional:tt)*]
        $(#[$ometa:meta])* $ofield:ident : $oty:ty = $def:expr => $method:ident , $($rest:tt)*
    ) => {
        props_struct! { @munch $(#[$meta])* $name [$($required)*] [
            $($optional)*
            ( $(#[$ometa])* $ofield : $oty ; $method ; $def )
        ] $($rest)* }
    };
    (@munch $(#[$meta:meta])* $name:ident [$($required:tt)*] [$($optional:tt)*]
        $(#[$ometa:meta])* $ofield:ident : $oty:ty = $def:expr => $method:ident
    ) => {
        props_struct! { @munch $(#[$meta])* $name [$($required)*] [
            $($optional)*
            ( $(#[$ometa])* $ofield : $oty ; $method ; $def )
        ] }
    };
    (@munch $(#[$meta:meta])* $name:ident [$($required:tt)*] [$($optional:tt)*]
        $(#[$ometa:meta])* $ofield:ident : $oty:ty , $($rest:tt)*
    ) => {
        props_struct! { @munch $(#[$meta])* $name [$($required)*] [
            $($optional)*
            ( $(#[$ometa])* $ofield : $oty ; none )
        ] $($rest)* }
    };
    (@munch $(#[$meta:meta])* $name:ident [$($required:tt)*] [$($optional:tt)*]
        $(#[$ometa:meta])* $ofield:ident : $oty:ty
    ) => {
        props_struct! { @munch $(#[$meta])* $name [$($required)*] [
            $($optional)*
            ( $(#[$ometa])* $ofield : $oty ; none )
        ] }
    };

    // -- generation -------------------------------------------------------

    (@generate $(#[$meta:meta])* $name:ident
        [ $( $(#[$rmeta:meta])* $rfield:ident : $rty:ty ),* $(,)? ]
        [ $( ( $(#[$ometa:meta])* $ofield:ident : $oty:ty ; $($tail:tt)* ) )* ]
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
        #[serde(deny_unknown_fields)]
        pub struct $name {
            $(
                $(#[$rmeta])*
                pub $rfield: Prop<$rty>,
            )*
            $(
                $(#[$ometa])*
                #[serde(default, skip_serializing_if = "Option::is_none")]
                pub $ofield: Option<Prop<$oty>>,
            )*
        }

        impl $name {
            /// Every prop name this primitive accepts, in file-format spelling.
            pub const NAMES: &'static [&'static str] = &[
                $(stringify!($rfield),)*
                $(stringify!($ofield),)*
            ];
            /// Required prop names (absence is a parse error).
            pub const REQUIRED: &'static [&'static str] = &[
                $(stringify!($rfield),)*
            ];
            /// True when the struct holds no prop at all: impossible when it
            /// has required fields, otherwise every optional field absent.
            pub fn is_empty(&self) -> bool {
                const HAS_REQUIRED: bool = !<[&str]>::is_empty(&[$(stringify!($rfield)),*]);
                !HAS_REQUIRED $( && self.$ofield.is_none() )*
            }
            /// Names of the fields currently present (required ones always).
            pub fn names(&self) -> Vec<&'static str> {
                let mut names = vec![$(stringify!($rfield),)*];
                $( if self.$ofield.is_some() { names.push(stringify!($ofield)); } )*
                names
            }
            /// `@props.x` holes held by this struct's fields.
            pub fn holes(&self) -> Vec<&str> {
                let mut holes = Vec::new();
                $( if let Prop::Hole(h) = &self.$rfield { holes.push(h.as_str()); } )*
                $( if let Some(Prop::Hole(h)) = &self.$ofield { holes.push(h.as_str()); } )*
                holes
            }
        }

        props_struct! { @accessors $name; $( ( $(#[$ometa])* $ofield : $oty ; $($tail)* ) )* }
    };

    // -- default accessors (one impl block per defaulted field) -----------

    (@accessors $name:ident;) => {};

    (@accessors $name:ident; ( $(#[$m:meta])* $f:ident : $t:ty ; none ) $($rest:tt)*) => {
        props_struct! { @accessors $name; $($rest)* }
    };

    (@accessors $name:ident; ( $(#[$m:meta])* $f:ident : $t:ty ; $method:ident ; $def:expr ) $($rest:tt)*) => {
        impl $name {
            /// The prop's value, or its documented default when the prop is
            /// absent. `None` when the prop holds an unresolved hole or ref.
            pub fn $method(&self) -> Option<$t> {
                match &self.$f {
                    Some(Prop::Value(v)) => Some(v.clone()),
                    Some(Prop::Hole(_)) | Some(Prop::Ref(_)) => None,
                    None => Some($def),
                }
            }
        }
        props_struct! { @accessors $name; $($rest)* }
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
            box,
            sizing,
            grid_child,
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
            /// Wrapping mode; default `wrap`. `nowrap` never soft-wraps:
            /// the text measures and reports its full unwrapped width so an
            /// enclosing horizontal scroller gets a positive scroll range.
            wrap: TextWrap = TextWrap::Wrap => wrap_or_default,
            sizing,
            grid_child,
        }
    }
}

props_struct! {
    /// `image` — leaf: an asset reference from the project asset registry.
    /// Until the registry lands (docs/ir-data-events.md §4), the canvas
    /// resolves `src` as a root-relative file path under the project's
    /// `assets_root` (issue #36; semantics in docs/ir-primitives.md).
    pub struct ImageProps {
        required {
            /// Asset reference: the registry's bare id ultimately; for the
            /// canvas today, a relative file path under `assets_root`
            /// (PNG/JPEG paint; anything else diagnoses).
            src: String,
        }
        optional {
            /// Object-fit; default `fill`.
            fit: ObjectFit = ObjectFit::Fill => fit_or_default,
            /// Local import cropping.
            crop: Rect,
            /// Local import focal point.
            position: Point,
            sizing,
            grid_child,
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
            dismissible: bool = true => dismissible_or_default,
            box,
            sizing,
            grid_child,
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
            /// Start disabled (data, not paint).
            disabled: bool,
            box,
            sizing,
            grid_child,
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
            input_type: InputType = InputType::Text => input_type_or_default,
            /// Maps to a textarea/editor class element; default `false`.
            multiline: bool = false => multiline_or_default,
            /// Optional Rhai validator returning bool; drives the `invalid`
            /// state. Written `fn:name`: the `fn:` prefix marks a function
            /// reference, distinct from the bare fn names used in `events`
            /// and from `@path` state refs.
            validator: FnName,
            /// Start read-only (the user cannot edit; the value still binds).
            readonly: bool,
            /// Start disabled (data, not paint).
            disabled: bool,
            sizing,
            grid_child,
        }
    }
}

props_struct! {
    /// `select` — leaf + value-selection contract. The option list is the
    /// sibling `options` field, not a prop.
    pub struct SelectProps {
        required {}
        optional {
            /// Placeholder text shown when no value is selected.
            placeholder: String,
            /// Start disabled (data, not paint).
            disabled: bool,
            sizing,
            grid_child,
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
            /// Start disabled (data, not paint).
            disabled: bool,
            box,
            sizing,
            grid_child,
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
            /// Start disabled (data, not paint).
            disabled: bool,
            box,
            sizing,
            grid_child,
        }
    }
}

props_struct! {
    /// `switch` — box + toggle contract (same shape as `checkbox`, different
    /// a11y role and export mapping).
    pub struct SwitchProps {
        required {}
        optional {
            /// Convenience text.
            label: String,
            /// Start disabled (data, not paint).
            disabled: bool,
            box,
            sizing,
            grid_child,
        }
    }
}

props_struct! {
    /// `slider` — leaf + drag-quantization contract.
    pub struct SliderProps {
        required {}
        optional {
            /// Default 0.
            min: Number = Number::Int(0) => min_or_default,
            /// Default 100.
            max: Number = Number::Int(100) => max_or_default,
            /// Default 1.
            step: Number = Number::Int(1) => step_or_default,
            /// Start disabled (data, not paint).
            disabled: bool,
            sizing,
            grid_child,
        }
    }
}

// ---------------------------------------------------------------------------
// Props: the storage type of `Node.props`
// ---------------------------------------------------------------------------

/// The props of a primitive node, externally tagged by the primitive name:
/// `"props": {"button": {"label": "Save", "variant": "primary"}}`.
///
/// `page` shares the `container` contract. Each variant is its own `$defs`
/// entry in the combined schema.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub enum PrimitiveProps {
    #[serde(rename = "page")]
    Page(ContainerProps),
    #[serde(rename = "container")]
    Container(ContainerProps),
    #[serde(rename = "text")]
    Text(TextProps),
    #[serde(rename = "image")]
    Image(ImageProps),
    #[serde(rename = "overlay")]
    Overlay(OverlayProps),
    #[serde(rename = "button")]
    Button(ButtonProps),
    #[serde(rename = "text_input")]
    TextInput(TextInputProps),
    #[serde(rename = "select")]
    Select(SelectProps),
    #[serde(rename = "checkbox")]
    Checkbox(CheckboxProps),
    #[serde(rename = "radio")]
    Radio(RadioProps),
    #[serde(rename = "switch")]
    Switch(SwitchProps),
    #[serde(rename = "slider")]
    Slider(SliderProps),
}

impl PrimitiveProps {
    /// The primitive this variant stores props for.
    pub fn kind(&self) -> NodeType {
        match self {
            PrimitiveProps::Page(_) => NodeType::Page,
            PrimitiveProps::Container(_) => NodeType::Container,
            PrimitiveProps::Text(_) => NodeType::Text,
            PrimitiveProps::Image(_) => NodeType::Image,
            PrimitiveProps::Overlay(_) => NodeType::Overlay,
            PrimitiveProps::Button(_) => NodeType::Button,
            PrimitiveProps::TextInput(_) => NodeType::TextInput,
            PrimitiveProps::Select(_) => NodeType::Select,
            PrimitiveProps::Checkbox(_) => NodeType::Checkbox,
            PrimitiveProps::Radio(_) => NodeType::Radio,
            PrimitiveProps::Switch(_) => NodeType::Switch,
            PrimitiveProps::Slider(_) => NodeType::Slider,
        }
    }

    /// Names of the props currently present.
    pub fn names(&self) -> Vec<&'static str> {
        match self {
            PrimitiveProps::Page(p) | PrimitiveProps::Container(p) => p.names(),
            PrimitiveProps::Text(p) => p.names(),
            PrimitiveProps::Image(p) => p.names(),
            PrimitiveProps::Overlay(p) => p.names(),
            PrimitiveProps::Button(p) => p.names(),
            PrimitiveProps::TextInput(p) => p.names(),
            PrimitiveProps::Select(p) => p.names(),
            PrimitiveProps::Checkbox(p) => p.names(),
            PrimitiveProps::Radio(p) => p.names(),
            PrimitiveProps::Switch(p) => p.names(),
            PrimitiveProps::Slider(p) => p.names(),
        }
    }

    /// `@props.x` holes held by the present fields.
    pub fn holes(&self) -> Vec<&str> {
        match self {
            PrimitiveProps::Page(p) | PrimitiveProps::Container(p) => p.holes(),
            PrimitiveProps::Text(p) => p.holes(),
            PrimitiveProps::Image(p) => p.holes(),
            PrimitiveProps::Overlay(p) => p.holes(),
            PrimitiveProps::Button(p) => p.holes(),
            PrimitiveProps::TextInput(p) => p.holes(),
            PrimitiveProps::Select(p) => p.holes(),
            PrimitiveProps::Checkbox(p) => p.holes(),
            PrimitiveProps::Radio(p) => p.holes(),
            PrimitiveProps::Switch(p) => p.holes(),
            PrimitiveProps::Slider(p) => p.holes(),
        }
    }

    /// True when no optional field is set.
    pub fn is_empty(&self) -> bool {
        match self {
            PrimitiveProps::Page(p) | PrimitiveProps::Container(p) => p.is_empty(),
            PrimitiveProps::Text(p) => p.is_empty(),
            PrimitiveProps::Image(p) => p.is_empty(),
            PrimitiveProps::Overlay(p) => p.is_empty(),
            PrimitiveProps::Button(p) => p.is_empty(),
            PrimitiveProps::TextInput(p) => p.is_empty(),
            PrimitiveProps::Select(p) => p.is_empty(),
            PrimitiveProps::Checkbox(p) => p.is_empty(),
            PrimitiveProps::Radio(p) => p.is_empty(),
            PrimitiveProps::Switch(p) => p.is_empty(),
            PrimitiveProps::Slider(p) => p.is_empty(),
        }
    }

    /// The `span` field of any variant (every primitive accepts the grid
    /// child placement prop — a grid child can be a leaf).
    pub fn span_prop(&self) -> &Option<Prop<GridSpan>> {
        match self {
            PrimitiveProps::Page(p) | PrimitiveProps::Container(p) => &p.span,
            PrimitiveProps::Text(p) => &p.span,
            PrimitiveProps::Image(p) => &p.span,
            PrimitiveProps::Overlay(p) => &p.span,
            PrimitiveProps::Button(p) => &p.span,
            PrimitiveProps::TextInput(p) => &p.span,
            PrimitiveProps::Select(p) => &p.span,
            PrimitiveProps::Checkbox(p) => &p.span,
            PrimitiveProps::Radio(p) => &p.span,
            PrimitiveProps::Switch(p) => &p.span,
            PrimitiveProps::Slider(p) => &p.span,
        }
    }
}

/// The `props` of a node (docs/ir.md §3).
///
/// - a **primitive** node stores [`PrimitiveProps`], tagged by the primitive
///   name — the tag must match the node's `type`;
/// - a **component instance** stores a free map, validated against the
///   component's `props_schema` (plus placement geometry of its root).
///
/// [`Node`]'s manual `Deserialize` impl dispatches on the node `type`, so a
/// primitive node's props are always the tagged typed shape and a component
/// instance's props are always a map — a single-key map whose key happens to
/// be a primitive name parses as a component map, not tagged props.
///
/// This type's own `Deserialize` keeps the old content-based heuristic (a
/// single-key object whose key is a primitive name parses as tagged
/// primitive props, anything else as a component map). It is now only used
/// by [`crate::node::NodePatch`], which has no `type` field to dispatch on:
/// patch props disambiguation is content-based and is checked against the
/// target node's type at validation time (a later wave implements that
/// check).
///
/// Absent props parse as `Props::default()` — an empty component map. The
/// sentinel is conscious: validation special-cases empty maps (a primitive
/// node with no props and a component instance with no props both validate),
/// and `skip_serializing_if = "Props::is_empty"` omits them on write.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum Props {
    /// `{"button": {...}}` — typed props of a primitive.
    Primitive(PrimitiveProps),
    /// `{"label": "Save"}` — props of a component instance.
    Component(BTreeMap<String, IrValue>),
}

impl<'de> Deserialize<'de> for Props {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // Content-based heuristic, kept only for [`crate::node::NodePatch`]
        // (a patch has no `type` field to dispatch on). Node props go through
        // the type-directed dispatch in `node::parse_node_props` instead.
        // JSON is the only format: buffer through serde_json::Value so the
        // tagged form can be parsed strictly.
        let value = serde_json::Value::deserialize(deserializer)?;
        if let serde_json::Value::Object(map) = &value
            && map.len() == 1
            && NodeType::try_from(map.keys().next().unwrap().as_str()).is_ok()
        {
            return PrimitiveProps::deserialize(value)
                .map(Props::Primitive)
                .map_err(de::Error::custom);
        }
        BTreeMap::<String, IrValue>::deserialize(value)
            .map(Props::Component)
            .map_err(de::Error::custom)
    }
}

impl Default for Props {
    fn default() -> Self {
        Props::Component(BTreeMap::new())
    }
}

impl Props {
    /// True when no prop is set (absent from the serialized node).
    pub fn is_empty(&self) -> bool {
        match self {
            Props::Primitive(p) => p.is_empty(),
            Props::Component(map) => map.is_empty(),
        }
    }

    /// Names of the props currently present.
    pub fn names(&self) -> Vec<&str> {
        match self {
            Props::Primitive(p) => p.names().into_iter().map(|n| n as &str).collect(),
            Props::Component(map) => map.keys().map(String::as_str).collect(),
        }
    }

    /// `@props.x` holes held by the props (primitive fields or map values).
    pub fn holes(&self) -> Vec<&str> {
        match self {
            Props::Primitive(p) => p.holes(),
            Props::Component(map) => map
                .values()
                .filter_map(|v| v.as_str())
                .filter(|s| s.starts_with("@props."))
                .collect(),
        }
    }

    /// The component-instance prop map, when this is one.
    pub fn as_component_map(&self) -> Option<&BTreeMap<String, IrValue>> {
        match self {
            Props::Component(map) => Some(map),
            Props::Primitive(_) => None,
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
    "col_gap", "position", "wrap",
];

/// True when the prop describes the node's own placement geometry rather than
/// its behaviour. Instance placement props of a component are checked against
/// this set (docs/ir-components.md).
///
/// `span` is deliberately NOT geometry: instance props are [`IrValue`] trees,
/// which cannot represent the null elements of the span shape, so explicit
/// grid placement stays a typed-props declaration (an instance prop named
/// `span` is rejected unless the component declares it in `props_schema`).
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

/// Required prop names of the primitive (enforced at parse by serde).
pub fn required_props(kind: NodeType) -> &'static [&'static str] {
    match kind {
        NodeType::Text => TextProps::REQUIRED,
        NodeType::Image => ImageProps::REQUIRED,
        NodeType::Radio => RadioProps::REQUIRED,
        _ => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json<T: serde::de::DeserializeOwned>(source: &str) -> T {
        serde_json::from_str(source).unwrap()
    }

    #[test]
    fn props_parse_tagged_by_primitive_name() {
        let p: Props = json(r#"{"button": {"label": "Save", "variant": "primary"}}"#);
        let Props::Primitive(PrimitiveProps::Button(b)) = &p else {
            panic!("expected button props, got {p:?}");
        };
        assert_eq!(b.label, Some(Prop::Value("Save".to_string())));
        assert_eq!(b.variant, Some(Prop::Value(ButtonVariant::Primary)));
        assert_eq!(p.names(), vec!["label", "variant"]);
    }

    #[test]
    fn props_accept_component_maps() {
        let p: Props = json(r#"{"label": "New", "dot": true}"#);
        let Props::Component(map) = &p else {
            panic!("expected component map, got {p:?}");
        };
        assert_eq!(map.len(), 2);
        assert_eq!(p.names(), vec!["dot", "label"]);
    }

    #[test]
    fn props_empty_is_omitted_shape() {
        let p: Props = json("{}");
        assert!(p.is_empty());
        assert_eq!(serde_json::to_string(&p).unwrap(), "{}");
    }

    #[test]
    fn holes_are_captured_in_typed_props() {
        // custom_button body: variant is a hole, label is a hole.
        let p: Props =
            json(r#"{"button": {"label": "@props.label", "variant": "@props.variant"}}"#);
        let Props::Primitive(PrimitiveProps::Button(b)) = &p else {
            panic!("expected button props");
        };
        assert_eq!(b.label.as_ref().unwrap().hole(), Some("@props.label"));
        assert_eq!(b.variant.as_ref().unwrap().hole(), Some("@props.variant"));
        let holes = p.holes();
        assert!(holes.contains(&"@props.label") && holes.contains(&"@props.variant"));
    }

    #[test]
    fn required_prop_missing_is_a_parse_error() {
        let err = serde_json::from_str::<Props>(r#"{"text": {"size": "$text.lg"}}"#);
        assert!(err.is_err(), "text without content must not parse: {err:?}");
    }

    #[test]
    fn unknown_prop_inside_a_variant_is_a_parse_error() {
        // deny_unknown_fields on the per-primitive struct.
        let err = serde_json::from_str::<PrimitiveProps>(r#"{"button": {"contnet": "x"}}"#);
        assert!(err.is_err());
    }

    #[test]
    fn wrong_value_kind_is_a_parse_error() {
        // placeholder is a string prop; a number is rejected by Prop<String>.
        assert!(
            serde_json::from_str::<PrimitiveProps>(r#"{"select": {"placeholder": 5}}"#).is_err()
        );
        // variant outside the closed enum is rejected (and is not a hole).
        assert!(
            serde_json::from_str::<PrimitiveProps>(r#"{"button": {"variant": "diagonal"}}"#)
                .is_err()
        );
    }

    #[test]
    fn sizing_and_grid_composites_parse() {
        let p: Props = json(
            r#"{"container": {"width": {"mode": "fixed", "value": 250}, "columns": [{"track": "adaptive", "min": 120}]}}"#,
        );
        let Props::Primitive(PrimitiveProps::Container(c)) = &p else {
            panic!("expected container props");
        };
        assert!(matches!(
            c.width,
            Some(Prop::Value(Size::Sizing(Sizing::Fixed { .. })))
        ));
        match &c.columns {
            Some(Prop::Value(cols)) => assert_eq!(cols.len(), 1),
            other => panic!("expected grid columns, got {other:?}"),
        }
    }

    #[test]
    fn token_and_spacing_shapes() {
        let p: Props =
            json(r#"{"container": {"gap": "$space.2", "padding": ["$space.1", "$space.2"]}}"#);
        let Props::Primitive(PrimitiveProps::Container(c)) = &p else {
            panic!("expected container props");
        };
        assert!(matches!(c.gap, Some(Prop::Value(Token(_)))));
        assert!(matches!(c.padding, Some(Prop::Value(Spacing::Edges(_)))));
        // A token ref must start with `$`.
        assert!(
            serde_json::from_str::<Props>(
                r#"{"container": {"gap": "space.2"}}"#.to_string().as_str()
            )
            .is_err()
        );
    }

    #[test]
    fn radio_requires_group_and_value() {
        let p: Props = json(r#"{"radio": {"group": "plan", "value": "pro"}}"#);
        let Props::Primitive(PrimitiveProps::Radio(r)) = &p else {
            panic!("expected radio props");
        };
        // Required fields are plain `Prop<String>` (the macro wraps them
        // itself), not double-wrapped.
        assert_eq!(r.group, Prop::Value("plan".to_string()));
        assert_eq!(r.value, Prop::Value("pro".to_string()));
        assert!(
            serde_json::from_str::<Props>(r#"{"radio": {"group": "plan"}}"#.to_string().as_str())
                .is_err()
        );
    }

    #[test]
    fn refs_in_prop_position_are_not_holes() {
        // A repeat-alias ref in prop position parses as Prop::Ref, so it is
        // not reported as a component hole.
        let p: Props = json(r#"{"text": {"content": "@c.name"}}"#);
        let Props::Primitive(PrimitiveProps::Text(t)) = &p else {
            panic!("expected text props");
        };
        assert_eq!(t.content.as_ref_str(), Some("@c.name"));
        assert_eq!(t.content.hole(), None);
        assert!(p.holes().is_empty());
    }

    #[test]
    fn default_accessors_cover_value_hole_ref_and_absent() {
        // Absent -> the documented default.
        let c: ContainerProps = json("{}");
        assert_eq!(c.layout_or_default(), Some(Layout::Column));
        assert_eq!(c.scroll_or_default(), Some(Scroll::None));
        assert_eq!(c.wrap_or_default(), Some(false));

        // Literal value -> the value.
        let c: ContainerProps = json(r#"{"layout": "row", "scroll": "vertical", "wrap": true}"#);
        assert_eq!(c.layout_or_default(), Some(Layout::Row));
        assert_eq!(c.scroll_or_default(), Some(Scroll::Vertical));
        assert_eq!(c.wrap_or_default(), Some(true));

        // Hole or ref -> None (unresolved).
        let c: ContainerProps = json(r#"{"layout": "@props.layout"}"#);
        assert_eq!(c.layout_or_default(), None);
        let c: ContainerProps = json(r#"{"layout": "@g.layout"}"#);
        assert_eq!(c.layout_or_default(), None);

        // Per-struct defaults from the docs tables.
        let o: OverlayProps = json("{}");
        assert_eq!(o.dismissible_or_default(), Some(true));
        let i: ImageProps = json(r#"{"src": "logo.png"}"#);
        assert_eq!(i.fit_or_default(), Some(ObjectFit::Fill));
        let t: TextInputProps = json("{}");
        assert_eq!(t.input_type_or_default(), Some(InputType::Text));
        assert_eq!(t.multiline_or_default(), Some(false));
        let s: SliderProps = json("{}");
        assert_eq!(s.min_or_default(), Some(Number::Int(0)));
        assert_eq!(s.max_or_default(), Some(Number::Int(100)));
        assert_eq!(s.step_or_default(), Some(Number::Int(1)));
        let s: SliderProps = json(r#"{"min": 2.5}"#);
        assert_eq!(s.min_or_default(), Some(Number::Float(2.5)));
        // Required fields get no accessor; a hole in a required field still
        // parses (Prop<String>) and is not a default case.
        let r: RadioProps = json(r#"{"group": "@props.group", "value": "pro"}"#);
        assert_eq!(r.group.hole(), Some("@props.group"));
    }

    #[test]
    fn text_wrap_prop_parses_and_defaults() {
        // Absent -> the documented default `wrap` (backward compatible).
        let t: TextProps = json(r#"{"content": "hello"}"#);
        assert_eq!(t.wrap_or_default(), Some(TextWrap::Wrap));
        assert_eq!(t.wrap, None);

        // Both closed-enum values parse.
        let t: TextProps = json(r#"{"content": "hello", "wrap": "wrap"}"#);
        assert_eq!(t.wrap_or_default(), Some(TextWrap::Wrap));
        let t: TextProps = json(r#"{"content": "hello", "wrap": "nowrap"}"#);
        assert_eq!(t.wrap_or_default(), Some(TextWrap::Nowrap));
        assert_eq!(t.wrap, Some(Prop::Value(TextWrap::Nowrap)));

        // Unknown values are parse errors (closed enum).
        assert!(
            serde_json::from_str::<Props>(r#"{"text": {"content": "x", "wrap": "diagonal"}}"#)
                .is_err()
        );
        // The box block's bool shape is not valid on a text node either:
        // same key, different (enum) meaning.
        assert!(
            serde_json::from_str::<Props>(r#"{"text": {"content": "x", "wrap": true}}"#).is_err()
        );

        // Hole or ref -> None (unresolved), like every defaulted prop.
        let t: TextProps = json(r#"{"content": "x", "wrap": "@props.wrap"}"#);
        assert_eq!(t.wrap_or_default(), None);
        let t: TextProps = json(r#"{"content": "x", "wrap": "@g.wrap"}"#);
        assert_eq!(t.wrap_or_default(), None);
    }

    #[test]
    fn shared_blocks_match_the_capability_layers() {
        let all = [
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
        ];
        for kind in all {
            let names = accepted_props(kind);
            // is_box() <=> the struct accepts the whole box block.
            assert_eq!(
                kind.is_box(),
                BOX_PROPS.iter().all(|p| names.contains(p)),
                "{kind:?}: is_box() disagrees with the accepted props"
            );
            if !kind.is_box() {
                // Leaves take the sizing block...
                assert!(
                    SIZING_PROPS.iter().all(|p| names.contains(p)),
                    "{kind:?}: leaf misses sizing props"
                );
                // ...and no box props. The documented exceptions, same JSON
                // key with a different meaning than the box block's prop
                // (docs/ir-primitives.md): `image.position` is the
                // focal-point prop (`Point`), not the box block's stack
                // `position` (`StackPosition`); `text.wrap` is the text
                // wrapping mode (`TextWrap`), not the box block's
                // flex-line `wrap` (bool).
                for p in BOX_PROPS {
                    if names.contains(p) {
                        assert!(
                            (kind == NodeType::Image && *p == "position")
                                || (kind == NodeType::Text && *p == "wrap"),
                            "leaf {kind:?} unexpectedly accepts box prop `{p}`"
                        );
                    }
                }
            }
        }
        // The shared blocks are wired into the generated helpers.
        assert!(ButtonProps::NAMES.contains(&"wrap"));
        assert!(ButtonProps::NAMES.contains(&"layout"));
        assert!(SliderProps::NAMES.contains(&"width"));
        assert!(!SliderProps::NAMES.contains(&"margin"));
        // `span` (the grid_child block) is accepted by EVERY node — a grid
        // child can be a leaf — but is not instance placement geometry
        // (instance props are IrValue trees, which cannot represent the
        // span shape's null elements).
        for kind in all {
            assert!(
                accepted_props(kind).contains(&"span"),
                "{kind:?} must accept the grid child placement prop `span`"
            );
        }
        assert!(!is_geometry_prop("span"));
    }

    #[test]
    fn accepted_and_required_props_follow_the_tables() {
        assert!(accepted_props(NodeType::Slider).contains(&"width"));
        assert!(!accepted_props(NodeType::Slider).contains(&"margin"));
        assert!(accepted_props(NodeType::Button).contains(&"variant"));
        assert!(!accepted_props(NodeType::Text).contains(&"variant"));
        assert_eq!(required_props(NodeType::Text), &["content"]);
        assert_eq!(required_props(NodeType::Radio), &["group", "value"]);
        assert!(required_props(NodeType::Button).is_empty());
        assert!(is_geometry_prop("width"));
        assert!(is_geometry_prop("margin"));
        assert!(!is_geometry_prop("content"));
    }

    #[test]
    fn props_round_trip_through_json() {
        let p: Props = json(
            r#"{"text_input": {"placeholder": "Email", "input_type": "email", "disabled": true}}"#,
        );
        let s = serde_json::to_string(&p).unwrap();
        let back: Props = serde_json::from_str(&s).unwrap();
        assert_eq!(p, back);
    }

    // -- grid child placement (`span`) ------------------------------------

    fn span_of(source: &str) -> Option<Prop<GridSpan>> {
        let p: Props = json(source);
        let Props::Primitive(pp) = &p else {
            panic!("expected primitive props, got {p:?}");
        };
        pp.span_prop().clone()
    }

    #[test]
    fn span_parses_every_documented_shape() {
        // Fully explicit: column 2, row 1.
        assert_eq!(
            span_of(r#"{"container": {"span": [2, 1]}}"#),
            Some(Prop::Value(GridSpan {
                col: Some(2),
                row: Some(1)
            }))
        );
        // Null element: auto column, fixed row 2.
        assert_eq!(
            span_of(r#"{"container": {"span": [null, 2]}}"#),
            Some(Prop::Value(GridSpan {
                col: None,
                row: Some(2)
            }))
        );
        // Omitted trailing element: fixed column, auto row.
        assert_eq!(
            span_of(r#"{"container": {"span": [3]}}"#),
            Some(Prop::Value(GridSpan {
                col: Some(3),
                row: None
            }))
        );
        assert_eq!(
            span_of(r#"{"container": {"span": [3, null]}}"#),
            Some(Prop::Value(GridSpan {
                col: Some(3),
                row: None
            }))
        );
        // Both auto: well-formed, equivalent to no span.
        assert_eq!(
            span_of(r#"{"container": {"span": [null, null]}}"#),
            Some(Prop::Value(GridSpan {
                col: None,
                row: None
            }))
        );
        // Every primitive accepts the prop, leaves included.
        assert!(span_of(r#"{"text": {"content": "x", "span": [1, 1]}}"#).is_some());
        assert!(span_of(r#"{"slider": {"span": [1, 2]}}"#).is_some());
        // Hole and ref strings keep their meaning.
        assert_eq!(
            span_of(r#"{"container": {"span": "@props.span"}}"#),
            Some(Prop::Hole("@props.span".to_string()))
        );
        assert_eq!(
            span_of(r#"{"container": {"span": "@g.span"}}"#),
            Some(Prop::Ref("@g.span".to_string()))
        );
        // Absent prop.
        assert_eq!(span_of(r#"{"container": {}}"#), None);
    }

    #[test]
    fn span_malformed_shapes_are_parse_errors() {
        for bad in [
            r#"{"container": {"span": []}}"#,
            r#"{"container": {"span": [1, 2, 3]}}"#,
            r#"{"container": {"span": [0, 1]}}"#,
            r#"{"container": {"span": [-1, 2]}}"#,
            r#"{"container": {"span": [1.5, 2]}}"#,
            r#"{"container": {"span": ["a", 1]}}"#,
            r#"{"container": {"span": [true, 1]}}"#,
            r#"{"container": {"span": "2, 1"}}"#,
            r#"{"container": {"span": 5}}"#,
            r#"{"container": {"span": true}}"#,
            r#"{"container": {"span": null}}"#,
            r#"{"container": {"span": {"col": 2, "row": 1}}}"#,
        ] {
            assert!(
                serde_json::from_str::<Props>(bad).is_err(),
                "malformed span must not parse: {bad}"
            );
        }
    }

    #[test]
    fn span_serializes_as_the_two_element_array_and_round_trips() {
        // A trailing auto is written as an explicit null.
        let span = GridSpan {
            col: Some(2),
            row: None,
        };
        assert_eq!(serde_json::to_string(&span).unwrap(), "[2,null]");
        let span = GridSpan {
            col: None,
            row: Some(2),
        };
        assert_eq!(serde_json::to_string(&span).unwrap(), "[null,2]");

        // Whole-props round trip, null element included.
        let p: Props = json(r#"{"container": {"span": [null, 2], "layout": "grid"}}"#);
        let s = serde_json::to_string(&p).unwrap();
        let back: Props = serde_json::from_str(&s).unwrap();
        assert_eq!(p, back);
        // The omitted form re-serializes to the explicit two-element form.
        let p: Props = json(r#"{"container": {"span": [2]}}"#);
        let s = serde_json::to_string(&p).unwrap();
        assert!(s.contains("[2,null]"), "got {s}");
        let back: Props = serde_json::from_str(&s).unwrap();
        assert_eq!(p, back);
    }

    #[test]
    fn span_schema_documents_the_array_shape() {
        let schema = schemars::schema_for!(GridSpan);
        let value = serde_json::to_value(&schema).unwrap();
        assert_eq!(value["type"], "array");
        assert_eq!(value["minItems"], 1);
        assert_eq!(value["maxItems"], 2);
        let items = &value["items"];
        assert_eq!(items["minimum"], 1);
        let types = items["type"].as_array().expect("integer-or-null type");
        assert!(types.contains(&serde_json::json!("integer")));
        assert!(types.contains(&serde_json::json!("null")));
    }

    fn span(col: Option<u32>, row: Option<u32>) -> Option<GridSpan> {
        Some(GridSpan { col, row })
    }

    fn cells(assignment: &GridAssignment) -> Vec<(usize, usize)> {
        assignment.cells.iter().map(|c| (c.row, c.col)).collect()
    }

    #[test]
    fn assign_grid_cells_auto_flow_matches_row_major_chunking() {
        let assignment = assign_grid_cells(&[None, None, None, None, None], 3);
        assert_eq!(cells(&assignment), [(0, 0), (0, 1), (0, 2), (1, 0), (1, 1)]);
        assert!(assignment.rejected.is_empty());
        // A zero column count clamps to one column.
        let assignment = assign_grid_cells(&[None, None], 0);
        assert_eq!(cells(&assignment), [(0, 0), (1, 0)]);
    }

    #[test]
    fn assign_grid_cells_explicit_claims_win_over_auto_flow() {
        // The explicit child is declared AFTER an auto child: the explicit
        // claim still wins its cell and the auto child flows around it.
        let assignment = assign_grid_cells(&[None, span(Some(1), Some(1))], 2);
        assert_eq!(cells(&assignment), [(0, 1), (0, 0)]);
        assert!(assignment.rejected.is_empty());

        // Auto children fill the remaining cells in source order.
        let assignment = assign_grid_cells(
            &[None, span(Some(2), Some(1)), None, span(Some(1), Some(2))],
            3,
        );
        assert_eq!(cells(&assignment), [(0, 0), (0, 1), (0, 2), (1, 0)]);
        assert!(assignment.rejected.is_empty());
    }

    #[test]
    fn assign_grid_cells_rejects_conflicts_and_out_of_range() {
        // Two children claiming the same cell: the later one is rejected and
        // defensively auto-placed.
        let assignment =
            assign_grid_cells(&[span(Some(1), Some(1)), span(Some(1), Some(1)), None], 2);
        assert_eq!(
            assignment.rejected,
            [GridRejection {
                child: 1,
                reason: GridRejectionReason::CellAlreadyClaimed
            }]
        );
        assert_eq!(cells(&assignment), [(0, 0), (0, 1), (1, 0)]);

        // Column beyond the declared track count.
        let assignment = assign_grid_cells(&[span(Some(3), Some(1)), None], 2);
        assert_eq!(
            assignment.rejected,
            [GridRejection {
                child: 0,
                reason: GridRejectionReason::ColumnOutOfRange
            }]
        );
        assert_eq!(cells(&assignment), [(0, 0), (0, 1)]);
    }

    #[test]
    fn assign_grid_cells_partial_spans_take_the_first_free_cell() {
        // Column fixed, row auto: the earliest row with that column free.
        let assignment = assign_grid_cells(&[span(Some(2), Some(1)), span(Some(2), None), None], 2);
        assert_eq!(cells(&assignment), [(0, 1), (1, 1), (0, 0)]);
        assert!(assignment.rejected.is_empty());

        // Row fixed, column auto: the first free column in that row.
        let assignment = assign_grid_cells(&[None, span(None, Some(1))], 3);
        assert_eq!(cells(&assignment), [(0, 1), (0, 0)]);
        assert!(assignment.rejected.is_empty());

        // A row claimed by more children than the grid has columns.
        let assignment = assign_grid_cells(
            &[
                span(None, Some(1)),
                span(None, Some(1)),
                span(None, Some(1)),
            ],
            2,
        );
        assert_eq!(
            assignment.rejected,
            [GridRejection {
                child: 2,
                reason: GridRejectionReason::RowFull
            }]
        );
        assert_eq!(cells(&assignment), [(0, 0), (0, 1), (1, 0)]);

        // A partial span with an out-of-range column is rejected too.
        let assignment = assign_grid_cells(&[span(Some(4), None)], 3);
        assert_eq!(
            assignment.rejected,
            [GridRejection {
                child: 0,
                reason: GridRejectionReason::ColumnOutOfRange
            }]
        );
    }

    #[test]
    fn assign_grid_cells_never_overlaps_and_extends_rows() {
        // A child placed far down extends the grid; empty rows in between
        // stay empty (the emit renders them as empty tracks).
        let assignment = assign_grid_cells(&[span(Some(1), Some(3)), None], 2);
        assert_eq!(cells(&assignment), [(2, 0), (0, 0)]);
        assert!(assignment.rejected.is_empty());
        // No two children share a cell, ever.
        let mut seen = std::collections::HashSet::new();
        for cell in &assignment.cells {
            assert!(seen.insert((cell.row, cell.col)), "overlap at {cell:?}");
        }
    }
}
