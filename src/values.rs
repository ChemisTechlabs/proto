//! Value-level types shared by every IR document: the untyped value, the
//! hole/ref-tolerant prop wrapper, the schema version, the reference
//! newtypes, and viewport geometry.
//!
//! JSON is the only format (docs/ir.md Formats): every document is a JSON
//! value, externally tagged at the root (`{"Frame": {...}}`). Every type here
//! derives [`schemars::JsonSchema`] so the combined schema
//! (`schemas/ir.schema.json`, `proto schema`) is generated from these structs.
//!
//! Reference: docs/ir.md §3 (node envelope), docs/ir-styles.md §3 (tokens),
//! docs/ir-project.md §2 (viewport).

use schemars::{JsonSchema, Schema, SchemaGenerator};
use serde::de::{self, IntoDeserializer, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt;

/// Untyped value of a style entry, a state default, or inline data.
///
/// Prop values are typed by [`crate::primitives::Props`]; this type remains
/// for style entries, state defaults, select option values, variation props,
/// and inline `data.value`. Map vs list mirrors the JSON form: maps are keyed
/// by id (order is not data), lists keep declared order.
///
/// The `Int`/`Float` split is **semantic**, not syntactic sugar: whole
/// numbers must be written as bare integers, and `1` vs `1.0` are distinct
/// values for diffing (a patch that changes `1` to `1.0` is a real change).
/// Non-finite floats (NaN, ±∞) cannot arrive from JSON; values built in code
/// are meant to be rejected by validation (a later wave adds that check).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum IrValue {
    /// String: literal, token ref (`$...`), state ref (`@...`), or fn ref (`fn:...`).
    Str(String),
    /// Integer literal. Whole numbers must be written bare (`1`, not `1.0`).
    Int(i64),
    /// Float literal. Distinct from `Int` for diffing (`1.0` != `1`).
    Float(f64),
    /// Boolean literal.
    Bool(bool),
    /// Composite/nested value (e.g. sizing `{ "mode": "fixed", "value": 20 }`,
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

    /// Deserialize this value into a typed shape, e.g. a prop value or a
    /// variation prop read out of an untyped map (docs/ir-lifecycle.md §2).
    pub fn to_typed<T: serde::de::DeserializeOwned>(&self) -> Result<T, PropError> {
        T::deserialize(self.clone().into_deserializer())
    }
}

/// A prop value: a typed value, a component hole (`@props.x` / `@events.x`)
/// that the instance fills, or a reference (`@...`) resolved against the
/// runtime scope (docs/ir-components.md, docs/ir-data-events.md).
///
/// Inside a component body a prop may be a hole instead of a literal, so
/// structured prop fields are `Option<Prop<T>>`: deserialization accepts a
/// typed value, an `@props.x`/`@events.x` string as a hole, or any other
/// `@...` string as a reference (repeat aliases like `@g.title`, state refs
/// like `@form.email`). Serialization is transparent (each variant writes as
/// its inner value), so the JSON shape is unchanged by the wrapper.
#[derive(Debug, Clone, PartialEq)]
pub enum Prop<T> {
    /// Typed value.
    Value(T),
    /// Component hole: `@props.x` or `@events.x`, filled by the instance.
    Hole(String),
    /// Reference resolved at runtime: `@g.title` (repeat alias), `@form.email`
    /// (state), `@data.users` (inline data).
    Ref(String),
}

impl<T> Prop<T> {
    /// The hole string when this is a hole (`@props.x` / `@events.x`).
    pub fn hole(&self) -> Option<&str> {
        match self {
            Prop::Hole(s) => Some(s),
            _ => None,
        }
    }

    /// The reference string when this is a ref (`@...` other than a hole).
    pub fn as_ref_str(&self) -> Option<&str> {
        match self {
            Prop::Ref(s) => Some(s),
            _ => None,
        }
    }
}

impl<T: Serialize> Serialize for Prop<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Prop::Value(value) => value.serialize(serializer),
            Prop::Hole(hole) => hole.serialize(serializer),
            Prop::Ref(reference) => reference.serialize(serializer),
        }
    }
}

impl<'de, T: serde::de::DeserializeOwned> Deserialize<'de> for Prop<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // JSON is the only format: buffer through IrValue. A string starting
        // with `@props.` or `@events.` is a component hole; any other `@...`
        // string (len > 1) is a runtime reference; anything else is read as
        // the typed value, so wrong value kinds and unknown enum variants
        // stay parse errors.
        let value = IrValue::deserialize(deserializer)?;
        match value {
            IrValue::Str(s) if s.starts_with("@props.") || s.starts_with("@events.") => {
                Ok(Prop::Hole(s))
            }
            IrValue::Str(s) if s.len() > 1 && s.starts_with('@') => Ok(Prop::Ref(s)),
            other => T::deserialize(other.into_deserializer())
                .map(Prop::Value)
                .map_err(de::Error::custom),
        }
    }
}

/// Manual [`JsonSchema`] impl: the derived one named generic instantiations
/// `Prop`, `Prop2`, ... in generation order, which made `$defs` keys
/// order-dependent. The name is now derived from the inner type
/// (`Prop_Layout`, `Prop_Token`, `Prop_string` for `String` — schemars uses
/// JSON-type names for primitives), and the schema is `anyOf` the inner
/// schema or an `@`-prefixed string (holes and refs both write as strings).
impl<T: JsonSchema> JsonSchema for Prop<T> {
    fn schema_name() -> Cow<'static, str> {
        Cow::Owned(format!("Prop_{}", T::schema_name()))
    }

    fn json_schema(generator: &mut SchemaGenerator) -> Schema {
        schemars::json_schema!({
            "anyOf": [
                generator.subschema_for::<T>(),
                { "type": "string", "pattern": "^@" }
            ]
        })
    }
}

/// Error raised while reading a typed shape out of an [`IrValue`].
///
/// The message keeps serde's wording (`unknown field ...`, `missing field ...`,
/// `invalid type: ...`).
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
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

/// A ref path after its prefix: `segment ("." segment)*`, where a segment is
/// one or more characters of `[A-Za-z0-9_-]`. Shared by the reference
/// newtypes below (docs/ir.md §3 "References").
fn is_ref_path(s: &str) -> bool {
    !s.is_empty()
        && s.split('.').all(|segment| {
            !segment.is_empty()
                && segment
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        })
}

/// Token reference, e.g. `$color.primary` (DTCG alias form).
///
/// Shape: `$` + ref path (`$color.surface-raised`, `$space.1`). The reference
/// itself is resolved in pipeline step 6; the newtype documents the value
/// space and [`TokenRef::is_valid`] shape-checks it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct TokenRef(pub String);

impl TokenRef {
    /// A token ref is `$` followed by a ref path.
    pub fn is_valid(s: &str) -> bool {
        s.strip_prefix('$').is_some_and(is_ref_path)
    }
}

/// State reference, e.g. `@form.email`. Pure reference, no expressions.
///
/// Shape: `@` + ref path (`@form.email`, `@c.code`, `@data.users`,
/// `@ui.modal_open`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct StateRef(pub String);

impl StateRef {
    /// A state ref is `@` followed by a ref path.
    pub fn is_valid(s: &str) -> bool {
        s.strip_prefix('@').is_some_and(is_ref_path)
    }
}

/// Named Rhai function reference, e.g. `fn:has_error` (visibility) or
/// `fn:validate_email` (validator).
///
/// Shape: `fn:` + a Rhai identifier (`[A-Za-z_][A-Za-z0-9_]*`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct FnRef(pub String);

impl FnRef {
    /// A fn ref is `fn:` followed by a Rhai identifier.
    pub fn is_valid(s: &str) -> bool {
        let Some(name) = s.strip_prefix("fn:") else {
            return false;
        };
        let mut chars = name.chars();
        match chars.next() {
            Some(first) if first.is_ascii_alphabetic() || first == '_' => {}
            _ => return false,
        }
        chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
    }
}

/// Event callback value (docs/ir.md §3, docs/ir-data-events.md §2): a bare
/// Rhai fn name (`save_form`), or an `@events.x` hole in a component body
/// that the instance fills. The `fn:` prefix belongs to visibility/validator
/// refs, not event values.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct EventRef(pub String);

impl EventRef {
    /// A bare Rhai identifier, or an `@events.x` component hole whose path
    /// follows the ref-path rule.
    pub fn is_valid(s: &str) -> bool {
        if let Some(rest) = s.strip_prefix("@events.") {
            return is_ref_path(rest);
        }
        let mut chars = s.chars();
        match chars.next() {
            Some(first) if first.is_alphabetic() || first == '_' => {}
            _ => return false,
        }
        chars.all(|c| c.is_alphanumeric() || c == '_')
    }
}

/// The scope a reference string resolves in, from [`classify_ref`].
///
/// Wave 3D1b (B9/B10) classifies every string-bearing position uniformly so
/// the validator can apply one set of scope rules everywhere (see
/// `validate.rs`): holes only inside component bodies, alias refs only inside
/// an enclosing `repeat.as`/`options.as` scope, `@option.*` only inside
/// select option templates, state refs against declared frame state paths,
/// data refs against declared frame data names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefScope {
    /// `$group.name` token reference.
    Token,
    /// `fn:name` named Rhai function reference.
    Fn,
    /// `@props.x` component hole, filled by the instance.
    PropsHole,
    /// `@events.x` component hole, filled by the instance.
    EventsHole,
    /// `@data.<path>` frame data reference (bare `@data` addresses the inline
    /// root — docs/ir-data-events.md §1).
    DataRef,
    /// `@option.*` select-option template reference.
    OptionRef,
    /// Any other `@<seg>(.<seg>)*`: resolves as a repeat/select-option alias
    /// ref when an enclosing alias matches the first segment, otherwise as a
    /// frame state ref.
    AliasOrState,
}

/// Classify a reference string by scope. Returns `None` for strings that are
/// not references at all (literals) and for malformed reference shapes —
/// callers that require a ref distinguish the two by the prefix (`@`, `$`,
/// `fn:`).
///
/// Shape rules reuse the tightened [`TokenRef`]/[`StateRef`]/[`FnRef`]
/// `is_valid` segment rules. Bare `@data` classifies as [`RefScope::DataRef`]
/// (the inline-root alias, docs/ir-data-events.md §1); bare `@option` does
/// not (the docs only ever write `@option.<field>`).
pub fn classify_ref(s: &str) -> Option<RefScope> {
    if s.starts_with('$') {
        return TokenRef::is_valid(s).then_some(RefScope::Token);
    }
    if s.starts_with("fn:") {
        return FnRef::is_valid(s).then_some(RefScope::Fn);
    }
    let rest = s.strip_prefix('@')?;
    if !is_ref_path(rest) {
        return None;
    }
    if rest == "data" || rest.starts_with("data.") {
        return Some(RefScope::DataRef);
    }
    if let Some(name) = rest.strip_prefix("props.") {
        return is_ref_path(name).then_some(RefScope::PropsHole);
    }
    if let Some(name) = rest.strip_prefix("events.") {
        return is_ref_path(name).then_some(RefScope::EventsHole);
    }
    if rest.starts_with("option.") {
        return Some(RefScope::OptionRef);
    }
    Some(RefScope::AliasOrState)
}

/// Named viewport preset (docs/ir-project.md §2): desktop 1440x900,
/// laptop 1280x800, tablet 834x1112, mobile 390x844. Unknown presets are
/// parse errors, so the validator's preset list check is redundant with
/// this enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ViewportPreset {
    Desktop,
    Laptop,
    Tablet,
    Mobile,
}

impl ViewportPreset {
    /// snake_case name as written in `preset: "..."`.
    pub fn as_str(&self) -> &'static str {
        match self {
            ViewportPreset::Desktop => "desktop",
            ViewportPreset::Laptop => "laptop",
            ViewportPreset::Tablet => "tablet",
            ViewportPreset::Mobile => "mobile",
        }
    }
}

/// Render rectangle of a frame, or a placement's viewport override.
///
/// Two closed shapes: `{ "preset": "desktop" }` (a [`ViewportPreset`]) or
/// `{ "width": 1440, "height": 900 }`. `deny_unknown_fields` makes
/// mixed-shape objects (e.g. `{"preset": "desktop", "width": 100}`) parse
/// errors instead of silently dropping keys.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged, deny_unknown_fields)]
pub enum Viewport {
    /// `{ "preset": "desktop" }`
    Preset { preset: ViewportPreset },
    /// `{ "width": 1440, "height": 900 }`
    Size { width: u32, height: u32 },
}

impl Viewport {
    /// Effective pixel size `(width, height)`. Presets map to the dimensions
    /// documented in docs/ir-project.md §2; an explicit size returns its
    /// own dimensions.
    pub fn size(&self) -> (u32, u32) {
        match self {
            Viewport::Preset { preset } => match preset {
                ViewportPreset::Desktop => (1440, 900),
                ViewportPreset::Laptop => (1280, 800),
                ViewportPreset::Tablet => (834, 1112),
                ViewportPreset::Mobile => (390, 844),
            },
            Viewport::Size { width, height } => (*width, *height),
        }
    }
}

/// Position on the absolute board canvas (px).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Position {
    /// Horizontal board coordinate, in px.
    pub x: i64,
    /// Vertical board coordinate, in px.
    pub y: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json<T: serde::de::DeserializeOwned>(source: &str) -> T {
        serde_json::from_str(source).unwrap()
    }

    #[test]
    fn ir_value_parses_every_shape() {
        // String, int, bool, map (sizing composite), list (grid track list).
        let v: IrValue = json(r#""$color.primary""#);
        assert_eq!(v, IrValue::Str("$color.primary".into()));

        let v: IrValue = json("60");
        assert_eq!(v, IrValue::Int(60));

        let v: IrValue = json("true");
        assert_eq!(v, IrValue::Bool(true));

        let v: IrValue = json(r#"{ "mode": "fixed", "value": 20 }"#);
        assert_eq!(
            v,
            IrValue::Map(BTreeMap::from([
                ("mode".into(), IrValue::Str("fixed".into())),
                ("value".into(), IrValue::Int(20)),
            ]))
        );

        let v: IrValue = json(r#"["fill", "fill"]"#);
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
        // Every ref shape used in the fixtures is accepted.
        assert!(TokenRef::is_valid("$color.primary"));
        assert!(TokenRef::is_valid("$color.surface-raised"));
        assert!(TokenRef::is_valid("$space.1"));
        assert!(TokenRef::is_valid("$text.lg"));
        assert!(StateRef::is_valid("@form.email"));
        assert!(StateRef::is_valid("@c.code"));
        assert!(StateRef::is_valid("@data.users"));
        assert!(StateRef::is_valid("@props.x"));
        assert!(StateRef::is_valid("@events.on_press"));
        assert!(StateRef::is_valid("@ui.modal_open"));
        assert!(StateRef::is_valid("@g.links"));
        assert!(FnRef::is_valid("fn:has_error"));
        assert!(FnRef::is_valid("fn:tab_is_specs"));

        // Degenerate shapes are rejected.
        assert!(!TokenRef::is_valid("color.primary"));
        assert!(!TokenRef::is_valid("$"));
        assert!(!TokenRef::is_valid("$ "));
        assert!(!TokenRef::is_valid("$color."));
        assert!(!TokenRef::is_valid("$color..x"));
        assert!(!StateRef::is_valid("form.email"));
        assert!(!StateRef::is_valid("@"));
        assert!(!StateRef::is_valid("a b"));
        assert!(!StateRef::is_valid("@form..email"));
        assert!(!FnRef::is_valid("has_error"));
        assert!(!FnRef::is_valid("fn:"));
        assert!(!FnRef::is_valid("fn:2fast"));
        assert!(!FnRef::is_valid("fn:has error"));
    }

    #[test]
    fn event_ref_accepts_fn_names_and_component_holes() {
        // Bare Rhai fn names, as in every fixture.
        assert!(EventRef::is_valid("save_form"));
        assert!(EventRef::is_valid("on_plan_change"));
        assert!(EventRef::is_valid("_internal_handler"));

        // Component holes: the instance fills them (custom_button).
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
    fn classify_ref_covers_every_scope() {
        // Token and fn refs.
        assert_eq!(classify_ref("$color.primary"), Some(RefScope::Token));
        assert_eq!(classify_ref("$space.1"), Some(RefScope::Token));
        assert_eq!(classify_ref("fn:has_error"), Some(RefScope::Fn));

        // Component holes.
        assert_eq!(classify_ref("@props.label"), Some(RefScope::PropsHole));
        assert_eq!(classify_ref("@events.on_press"), Some(RefScope::EventsHole));

        // Data refs, including the bare inline-root alias (settings.json).
        assert_eq!(classify_ref("@data.users"), Some(RefScope::DataRef));
        assert_eq!(classify_ref("@data"), Some(RefScope::DataRef));

        // Option-template refs.
        assert_eq!(classify_ref("@option.value"), Some(RefScope::OptionRef));
        assert_eq!(classify_ref("@option.index"), Some(RefScope::OptionRef));

        // Alias-or-state refs: repeat aliases, option aliases, state paths.
        assert_eq!(classify_ref("@g.title"), Some(RefScope::AliasOrState));
        assert_eq!(classify_ref("@c.code"), Some(RefScope::AliasOrState));
        assert_eq!(classify_ref("@form.email"), Some(RefScope::AliasOrState));
        assert_eq!(classify_ref("@ui.modal_open"), Some(RefScope::AliasOrState));
        assert_eq!(classify_ref("@row"), Some(RefScope::AliasOrState));

        // Literals and malformed shapes classify as None.
        assert_eq!(classify_ref("save_form"), None);
        assert_eq!(classify_ref("hello world"), None);
        assert_eq!(classify_ref(""), None);
        assert_eq!(classify_ref("@"), None);
        assert_eq!(classify_ref("@form..email"), None);
        assert_eq!(classify_ref("@props."), None);
        assert_eq!(classify_ref("@data."), None);
        assert_eq!(classify_ref("$"), None);
        assert_eq!(classify_ref("$color..x"), None);
        assert_eq!(classify_ref("fn:"), None);
        assert_eq!(classify_ref("fn:2fast"), None);

        // Prefix lookalikes are not holes/data/option refs.
        assert_eq!(classify_ref("@props"), Some(RefScope::AliasOrState));
        assert_eq!(classify_ref("@option"), Some(RefScope::AliasOrState));
        assert_eq!(classify_ref("@database.x"), Some(RefScope::AliasOrState));
        assert_eq!(classify_ref("@events"), Some(RefScope::AliasOrState));
    }

    #[test]
    fn viewport_preset_and_explicit() {
        let v: Viewport = json(r#"{ "preset": "mobile" }"#);
        assert_eq!(
            v,
            Viewport::Preset {
                preset: ViewportPreset::Mobile
            }
        );
        assert_eq!(ViewportPreset::Mobile.as_str(), "mobile");

        let v: Viewport = json(r#"{ "width": 1440, "height": 900 }"#);
        assert_eq!(
            v,
            Viewport::Size {
                width: 1440,
                height: 900
            }
        );

        // Round-trip: serialize keeps the parsed form.
        let json_str = serde_json::to_string(&v).unwrap();
        let v2: Viewport = serde_json::from_str(&json_str).unwrap();
        assert_eq!(v, v2);

        // Unknown presets are parse errors (the enum is closed).
        assert!(serde_json::from_str::<Viewport>(r#"{ "preset": "watch" }"#).is_err());

        // Mixed shapes are parse errors, not silently-dropped keys.
        assert!(
            serde_json::from_str::<Viewport>(r#"{ "preset": "desktop", "width": 100 }"#).is_err()
        );
        assert!(
            serde_json::from_str::<Viewport>(
                r#"{ "width": 100, "height": 100, "preset": "desktop" }"#
            )
            .is_err()
        );
    }

    #[test]
    fn viewport_size_covers_all_presets_and_explicit_size() {
        let preset = |name: &str| -> Viewport { json(&format!(r#"{{ "preset": "{name}" }}"#)) };
        assert_eq!(preset("desktop").size(), (1440, 900));
        assert_eq!(preset("laptop").size(), (1280, 800));
        assert_eq!(preset("tablet").size(), (834, 1112));
        assert_eq!(preset("mobile").size(), (390, 844));

        let explicit: Viewport = json(r#"{ "width": 396, "height": 484 }"#);
        assert_eq!(explicit.size(), (396, 484));
    }

    #[test]
    fn position_parses() {
        let p: Position = json(r#"{ "x": 1500, "y": 0 }"#);
        assert_eq!(p, Position { x: 1500, y: 0 });
    }

    #[test]
    fn prop_accepts_typed_value_hole_and_ref() {
        // Typed value parses as Value.
        let p: Prop<u32> = json("20");
        assert_eq!(p, Prop::Value(20));

        // `@props.x` / `@events.x` strings are component holes.
        let p: Prop<u32> = json(r#""@props.count""#);
        assert_eq!(p, Prop::Hole("@props.count".into()));
        assert_eq!(p.hole(), Some("@props.count"));
        assert_eq!(p.as_ref_str(), None);

        let p: Prop<u32> = json(r#""@events.on_press""#);
        assert_eq!(p, Prop::Hole("@events.on_press".into()));

        // Any other `@...` string is a runtime reference (repeat alias,
        // state ref), not a hole and not a failed typed parse.
        let p: Prop<u32> = json(r#""@g.title""#);
        assert_eq!(p, Prop::Ref("@g.title".into()));
        assert_eq!(p.hole(), None);
        assert_eq!(p.as_ref_str(), Some("@g.title"));

        let p: Prop<String> = json(r#""@form.email""#);
        assert_eq!(p, Prop::Ref("@form.email".into()));

        // A non-ref wrong kind is still an error.
        assert!(serde_json::from_str::<Prop<u32>>(r#""nope""#).is_err());
        assert!(serde_json::from_str::<Prop<u32>>(r#"{"a":1}"#.to_string().as_str()).is_err());

        // Serialization is transparent for all three variants.
        assert_eq!(serde_json::to_string(&Prop::Value(20u32)).unwrap(), "20");
        assert_eq!(
            serde_json::to_string(&Prop::<u32>::Hole("@props.count".into())).unwrap(),
            r#""@props.count""#
        );
        assert_eq!(
            serde_json::to_string(&Prop::<u32>::Ref("@g.title".into())).unwrap(),
            r#""@g.title""#
        );

        // Round-trip identity over the whole value space.
        for p in [
            Prop::Value(20u32),
            Prop::Hole("@props.count".into()),
            Prop::Ref("@g.title".into()),
        ] {
            let text = serde_json::to_string(&p).unwrap();
            let back: Prop<u32> = serde_json::from_str(&text).unwrap();
            assert_eq!(p, back);
        }
    }

    #[test]
    fn prop_wraps_enum_variants_and_rejects_unknown_ones() {
        #[derive(Debug, PartialEq, Deserialize)]
        #[serde(rename_all = "snake_case")]
        enum Layout {
            Row,
            Column,
        }

        let p: Prop<Layout> = json(r#""row""#);
        assert_eq!(p, Prop::Value(Layout::Row));

        let p: Prop<Layout> = json(r#""@props.layout""#);
        assert_eq!(p, Prop::Hole("@props.layout".into()));

        // A runtime ref is accepted for any T, not just strings.
        let p: Prop<Layout> = json(r#""@g.layout""#);
        assert_eq!(p, Prop::Ref("@g.layout".into()));

        assert!(serde_json::from_str::<Prop<Layout>>(r#""diagonal""#).is_err());
    }

    #[test]
    fn prop_schema_names_are_stable_per_inner_type() {
        // The manual JsonSchema impl names each instantiation after its
        // inner type, so `$defs` keys no longer depend on generation order.
        let schema: serde_json::Value =
            serde_json::from_str(&crate::schema::ir_schema_json()).unwrap();
        let defs = schema["$defs"].as_object().unwrap();
        // Primitive inner types use schemars' JSON-type names (lowercase).
        for name in ["Prop_string", "Prop_Layout", "Prop_Token", "Prop_boolean"] {
            assert!(defs.contains_key(name), "missing $defs entry `{name}`");
        }
        // No order-dependent numbered names remain.
        assert!(
            !defs.keys().any(|k| k.starts_with("Prop2") || k == "Prop"),
            "order-dependent Prop $defs names remain: {:?}",
            defs.keys()
                .filter(|k| k.starts_with("Prop"))
                .collect::<Vec<_>>()
        );
    }

    /// Sample struct exercising every shape the typed reads rely on: optional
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

    #[test]
    fn typed_read_accepts_the_value_shapes() {
        let v: IrValue = json(
            r#"{
                "content": "Hi",
                "layout": "row",
                "gap": "$space.2",
                "columns": [ "a", "b" ],
                "flags": true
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
        let v: IrValue = json(r#"{ "content": "Hi", "bogus": 1 }"#);
        let err = v.to_typed::<Sample>().unwrap_err();
        assert!(err.0.contains("unknown field `bogus`"), "got: {err}");
    }

    #[test]
    fn typed_read_reports_missing_required_and_wrong_kind() {
        let v: IrValue = json(r#"{ "layout": "row" }"#);
        let err = v.to_typed::<Sample>().unwrap_err();
        assert!(err.0.contains("missing field `content`"), "got: {err}");

        let v: IrValue = json(r#"{ "content": 7 }"#);
        let err = v.to_typed::<Sample>().unwrap_err();
        assert!(err.0.contains("invalid type"), "got: {err}");

        // An enum name outside the set is rejected.
        let v: IrValue = json(r#"{ "content": "Hi", "layout": "diagonal" }"#);
        let err = v.to_typed::<Sample>().unwrap_err();
        assert!(err.0.contains("unknown variant"), "got: {err}");
    }
}
