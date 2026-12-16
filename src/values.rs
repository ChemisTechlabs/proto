//! Value-level types shared by every IR document: the untyped prop/style
//! value, the schema version, the reference newtypes, and viewport geometry.
//!
//! Reference: docs/ir.md §3 (node envelope), docs/ir-styles.md §3 (tokens),
//! docs/ir-project.md §2 (viewport).

use serde::de::{self, IntoDeserializer, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

/// Untyped value of a prop, a style entry, a state default, or inline data.
///
/// Per-primitive prop structs (with `deny_unknown_fields`) constrain this
/// during the validation pass; the load parse keeps the raw value so that
/// component props (`@props.x`) and token refs (`$...`) stay untyped strings
/// until references are resolved.
///
/// Map vs list mirrors the file format: maps are keyed by id (order is not
/// data), lists keep declared order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum IrValue {
    /// String: literal, token ref (`$...`), state ref (`@...`), or fn ref (`fn:...`).
    Str(String),
    /// Integer literal.
    Int(i64),
    /// Float literal.
    Float(f64),
    /// Boolean literal.
    Bool(bool),
    /// Composite/nested value (e.g. sizing `( mode: "fixed", value: 20 )`,
    /// inline data records, literal style composites).
    Map(BTreeMap<String, IrValue>),
    /// Ordered list (e.g. inline data rows, grid track lists).
    List(Vec<IrValue>),
}

impl IrValue {
    /// String content when the value is a `Str`.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            IrValue::Str(s) => Some(s),
            _ => None,
        }
    }

    /// Deserialize this value into a typed shape, e.g. a per-primitive prop
    /// struct (docs/ir-lifecycle.md §2 step 3).
    ///
    /// The stored `props` map stays untyped at parse time; the validation pass
    /// runs it through this deserializer, so `deny_unknown_fields` reports
    /// unknown props and the field types report wrong value kinds.
    pub fn to_typed<T: serde::de::DeserializeOwned>(&self) -> Result<T, PropError> {
        T::deserialize(self.clone().into_deserializer())
    }
}

/// Error raised while reading a typed shape out of an [`IrValue`].
///
/// The message keeps serde's wording (`unknown field ...`, `missing field ...`,
/// `invalid type: ...`), which the validation pass wraps with the node path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PropError(pub String);

impl fmt::Display for PropError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for PropError {}

impl de::Error for PropError {
    fn custom<T: fmt::Display>(msg: T) -> Self {
        PropError(msg.to_string())
    }
}

impl<'de> IntoDeserializer<'de, PropError> for IrValue {
    type Deserializer = IrValueDeserializer;

    fn into_deserializer(self) -> IrValueDeserializer {
        IrValueDeserializer(self)
    }
}

/// Deserializer over an [`IrValue`] tree, so nested composites (sizing maps,
/// grid tracks, spacing lists) read like ordinary structs.
#[derive(Debug, Clone)]
pub struct IrValueDeserializer(IrValue);

impl<'de> de::Deserializer<'de> for IrValueDeserializer {
    type Error = PropError;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, PropError> {
        match self.0 {
            IrValue::Str(s) => visitor.visit_string(s),
            IrValue::Int(i) => visitor.visit_i64(i),
            IrValue::Float(f) => visitor.visit_f64(f),
            IrValue::Bool(b) => visitor.visit_bool(b),
            IrValue::Map(map) => visitor.visit_map(IrMapAccess {
                iter: map.into_iter(),
                value: None,
            }),
            IrValue::List(list) => visitor.visit_seq(IrSeqAccess {
                iter: list.into_iter(),
            }),
        }
    }

    /// Every optional prop is present-or-absent; a present key holds a value.
    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, PropError> {
        visitor.visit_some(self)
    }

    /// Unit-only enums (`layout`, `scroll`, `align`, ...) are plain strings.
    fn deserialize_enum<V: Visitor<'de>>(
        self,
        name: &'static str,
        _variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, PropError> {
        match self.0 {
            IrValue::Str(s) => {
                visitor.visit_enum(serde::de::value::StringDeserializer::<PropError>::new(s))
            }
            other => Err(PropError(format!(
                "expected one of the `{name}` variants as a string, found {}",
                other.shape()
            ))),
        }
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf unit unit_struct newtype_struct seq tuple tuple_struct
        map struct identifier ignored_any
    }
}

impl IrValue {
    /// Shape of the value, for error messages.
    fn shape(&self) -> &'static str {
        match self {
            IrValue::Str(_) => "a string",
            IrValue::Int(_) => "an integer",
            IrValue::Float(_) => "a float",
            IrValue::Bool(_) => "a boolean",
            IrValue::Map(_) => "a map",
            IrValue::List(_) => "a list",
        }
    }
}

struct IrMapAccess {
    iter: std::collections::btree_map::IntoIter<String, IrValue>,
    value: Option<IrValue>,
}

impl<'de> MapAccess<'de> for IrMapAccess {
    type Error = PropError;

    fn next_key_seed<K: de::DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, PropError> {
        match self.iter.next() {
            Some((key, value)) => {
                self.value = Some(value);
                seed.deserialize(key.into_deserializer()).map(Some)
            }
            None => Ok(None),
        }
    }

    fn next_value_seed<V: de::DeserializeSeed<'de>>(
        &mut self,
        seed: V,
    ) -> Result<V::Value, PropError> {
        match self.value.take() {
            Some(value) => seed.deserialize(value.into_deserializer()),
            None => Err(PropError("value requested before its key".into())),
        }
    }
}

struct IrSeqAccess {
    iter: std::vec::IntoIter<IrValue>,
}

impl<'de> SeqAccess<'de> for IrSeqAccess {
    type Error = PropError;

    fn next_element_seed<T: de::DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, PropError> {
        match self.iter.next() {
            Some(value) => seed.deserialize(value.into_deserializer()).map(Some),
            None => Ok(None),
        }
    }

    fn size_hint(&self) -> Option<usize> {
        Some(self.iter.len())
    }
}

/// Document schema version (semver: major = incompatible, minor = additive).
///
/// Serialized as a plain string. The migration chain (`v1 -> v2 -> ...`)
/// dispatches on this value at load.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SchemaVersion(pub String);

impl SchemaVersion {
    /// Parse into `(major, minor, patch)`. Rejects malformed versions.
    pub fn semver(&self) -> Option<(u64, u64, u64)> {
        let mut parts = self.0.split('.');
        let major = parts.next()?.parse().ok()?;
        let minor = parts.next()?.parse().ok()?;
        let patch = parts.next()?.parse().ok()?;
        if parts.next().is_some() {
            return None;
        }
        Some((major, minor, patch))
    }
}

/// Token reference, e.g. `$color.primary` (DTCG alias form).
///
/// Prefix enforced by the validation pass (`enforce` in the load pipeline,
/// docs/ir-lifecycle.md §2 step 6); the newtype documents the value space.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct TokenRef(pub String);

impl TokenRef {
    /// A token ref starts with `$` and has a non-empty path.
    pub fn is_valid(s: &str) -> bool {
        s.len() > 1 && s.starts_with('$') && !s[1..].is_empty()
    }
}

/// State reference, e.g. `@form.email`. Pure reference, no expressions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct StateRef(pub String);

impl StateRef {
    /// A state ref starts with `@` and has a non-empty path.
    pub fn is_valid(s: &str) -> bool {
        s.len() > 1 && s.starts_with('@') && !s[1..].is_empty()
    }
}

/// Named Rhai function reference, e.g. `fn:has_error` (visibility) or
/// `fn:validate_email` (validator).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FnRef(pub String);

impl FnRef {
    /// A fn ref starts with `fn:`.
    pub fn is_valid(s: &str) -> bool {
        s.len() > 3 && s.starts_with("fn:")
    }
}

/// Event callback value (docs/ir.md §3, docs/ir-data-events.md §2): a bare
/// Rhai fn name (`save_form`), or an `@events.x` hole in a component body
/// that the instance fills. The `fn:` prefix belongs to visibility/validator
/// refs, not event values.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EventRef(pub String);

impl EventRef {
    /// A bare Rhai identifier, or an `@events.x` component hole.
    pub fn is_valid(s: &str) -> bool {
        if let Some(rest) = s.strip_prefix("@events.") {
            return !rest.is_empty();
        }
        let mut chars = s.chars();
        match chars.next() {
            Some(first) if first.is_alphabetic() || first == '_' => {}
            _ => return false,
        }
        chars.all(|c| c.is_alphanumeric() || c == '_')
    }
}

/// Render rectangle of a frame, or a placement's viewport override.
///
/// Presets: desktop 1440x900, laptop 1280x800, tablet 834x1112,
/// mobile 390x844 (docs/ir-project.md §2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Viewport {
    /// `viewport: ( preset: "desktop" )`
    Preset { preset: String },
    /// `viewport: ( width: 1440, height: 900 )`
    Size { width: u32, height: u32 },
}

/// Position on the absolute board canvas (px).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Position {
    pub x: i64,
    pub y: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ir_value_parses_every_shape() {
        // String, int, bool, map (sizing composite), list (grid track list).
        let v: IrValue = crate::ron_parse("\"$color.primary\"").unwrap();
        assert_eq!(v, IrValue::Str("$color.primary".into()));

        let v: IrValue = crate::ron_parse("60").unwrap();
        assert_eq!(v, IrValue::Int(60));

        let v: IrValue = crate::ron_parse("true").unwrap();
        assert_eq!(v, IrValue::Bool(true));

        let v: IrValue = crate::ron_parse("( mode: \"fixed\", value: 20 )").unwrap();
        assert_eq!(
            v,
            IrValue::Map(BTreeMap::from([
                ("mode".into(), IrValue::Str("fixed".into())),
                ("value".into(), IrValue::Int(20)),
            ]))
        );

        let v: IrValue = crate::ron_parse("[\"fill\", \"fill\"]").unwrap();
        assert_eq!(
            v,
            IrValue::List(vec![
                IrValue::Str("fill".into()),
                IrValue::Str("fill".into())
            ])
        );
    }

    #[test]
    fn schema_version_semver() {
        let v = SchemaVersion("1.0.0".into());
        assert_eq!(v.semver(), Some((1, 0, 0)));
        let v = SchemaVersion("2.13.7".into());
        assert_eq!(v.semver(), Some((2, 13, 7)));

        assert_eq!(SchemaVersion("1.0".into()).semver(), None);
        assert_eq!(SchemaVersion("1.0.0.0".into()).semver(), None);
        assert_eq!(SchemaVersion("latest".into()).semver(), None);
    }

    #[test]
    fn ref_newtypes_validate_prefix() {
        assert!(TokenRef::is_valid("$color.primary"));
        assert!(!TokenRef::is_valid("color.primary"));
        assert!(!TokenRef::is_valid("$"));

        assert!(StateRef::is_valid("@form.email"));
        assert!(!StateRef::is_valid("form.email"));
        assert!(!StateRef::is_valid("@"));

        assert!(FnRef::is_valid("fn:has_error"));
        assert!(!FnRef::is_valid("has_error"));
        assert!(!FnRef::is_valid("fn:"));
    }

    #[test]
    fn event_ref_accepts_fn_names_and_component_holes() {
        // Bare Rhai fn names, as in every fixture.
        assert!(EventRef::is_valid("save_form"));
        assert!(EventRef::is_valid("on_plan_change"));
        assert!(EventRef::is_valid("_internal_handler"));

        // Component holes: the instance fills them (custom_button.ron).
        assert!(EventRef::is_valid("@events.on_press"));
        assert!(EventRef::is_valid("@events.on_change"));

        // Everything else is rejected: prefixes of other reference kinds,
        // empty/whitespace shapes, non-identifier characters.
        assert!(!EventRef::is_valid("fn:save_form"));
        assert!(!EventRef::is_valid("$color.primary"));
        assert!(!EventRef::is_valid("@props.label"));
        assert!(!EventRef::is_valid("@form.email"));
        assert!(!EventRef::is_valid("save form"));
        assert!(!EventRef::is_valid(""));
        assert!(!EventRef::is_valid("@events."));
        assert!(!EventRef::is_valid("2fast"));
    }

    #[test]
    fn viewport_preset_and_explicit() {
        let v: Viewport = crate::ron_parse("( preset: \"mobile\" )").unwrap();
        assert_eq!(
            v,
            Viewport::Preset {
                preset: "mobile".into()
            }
        );

        let v: Viewport = crate::ron_parse("( width: 1440, height: 900 )").unwrap();
        assert_eq!(
            v,
            Viewport::Size {
                width: 1440,
                height: 900
            }
        );

        // Round-trip: serialize keeps the parsed form.
        let ron_str = crate::ron_options().to_string(&v).unwrap();
        let v2: Viewport = ron::from_str(&ron_str).unwrap();
        assert_eq!(v, v2);
    }

    #[test]
    fn position_parses() {
        let p: Position = crate::ron_parse("( x: 1500, y: 0 )").unwrap();
        assert_eq!(p, Position { x: 1500, y: 0 });
    }

    /// Sample struct exercising every shape the prop structs rely on: optional
    /// fields, unit-only enums, nested maps and lists, required fields.
    #[derive(Debug, PartialEq, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Sample {
        content: String,
        #[serde(default)]
        layout: Option<Layout>,
        #[serde(default)]
        gap: Option<String>,
        #[serde(default)]
        columns: Option<Vec<String>>,
        #[serde(default)]
        flags: Option<bool>,
    }

    #[derive(Debug, PartialEq, Deserialize)]
    #[serde(rename_all = "snake_case")]
    enum Layout {
        Row,
        Column,
    }

    fn sample_props(ron: &str) -> IrValue {
        crate::ron_parse(ron).unwrap()
    }

    #[test]
    fn typed_read_accepts_the_prop_shapes() {
        let v = sample_props(
            r#"{
                "content": "Hi",
                "layout": "row",
                "gap": "$space.2",
                "columns": [ "a", "b" ],
                "flags": true,
            }"#,
        );
        let s: Sample = v.to_typed().unwrap();
        assert_eq!(s.content, "Hi");
        assert_eq!(s.layout, Some(Layout::Row));
        assert_eq!(s.gap.as_deref(), Some("$space.2"));
        assert_eq!(s.columns.unwrap().len(), 2);
        assert_eq!(s.flags, Some(true));
    }

    #[test]
    fn typed_read_reports_unknown_prop() {
        let v = sample_props(r#"{ "content": "Hi", "bogus": 1 }"#);
        let err = v.to_typed::<Sample>().unwrap_err();
        assert!(err.0.contains("unknown field `bogus`"), "got: {err}");
    }

    #[test]
    fn typed_read_reports_missing_required_and_wrong_kind() {
        let v = sample_props(r#"{ "layout": "row" }"#);
        let err = v.to_typed::<Sample>().unwrap_err();
        assert!(err.0.contains("missing field `content`"), "got: {err}");

        let v = sample_props(r#"{ "content": 7 }"#);
        let err = v.to_typed::<Sample>().unwrap_err();
        assert!(err.0.contains("invalid type"), "got: {err}");

        // An enum name outside the set is rejected.
        let v = sample_props(r#"{ "content": "Hi", "layout": "diagonal" }"#);
        let err = v.to_typed::<Sample>().unwrap_err();
        assert!(err.0.contains("unknown variant"), "got: {err}");
    }
}
