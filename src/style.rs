//! Local style: the paint vocabulary as a struct of optional fields.
//!
//! JSON is the only format (docs/ir.md Formats). `style` was a free map; it is
//! now a [`Style`] struct in which every used style key is an optional
//! property (`Option<IrValue>`), so the combined schema
//! (`schemas/ir.schema.json`, `proto schema`) documents each style key by
//! name. Values are token refs (`$...`), literals, or literal composites
//! (shadow/border maps); inside a component body a value may be an `@props.x`
//! hole (it arrives as a string).
//!
//! The vocabulary is closed: `deny_unknown_fields` makes unknown style keys
//! parse errors. Forward compatibility (new paint keys in later IR versions)
//! belongs to the schema-version minor-bump mechanism, not to a flatten
//! escape hatch. Spacing lives only in layout props — never in `style`.
//!
//! Reference: docs/ir-styles.md §2 (cascade, classes, states) and §3 (DTCG
//! mapping: `color` -> `color`/`background`/`border-color`, `dimension` ->
//! `radius`, `shadow`/`border`/`typography` composites, `number` ->
//! `opacity`/`line-height`, gradient refs in `background`).

use crate::values::IrValue;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Per-node (or per-class) paint overrides. Every field is optional; an empty
/// style serializes as `{}` and is omitted by the parent structs. Unknown
/// keys are parse errors (`deny_unknown_fields`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Style {
    /// Cross-axis alignment override (used by layout classes such as `center`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub align: Option<IrValue>,
    /// Paint fill: color or gradient token ref (`$color.*`, `$gradient.*`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<IrValue>,
    /// Border composite token ref (`$border.*`: color + width + style,
    /// with optional per-side width overrides under `sides`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub border: Option<IrValue>,
    /// Border color token ref (`$color.*`).
    #[serde(
        rename = "border-color",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub border_color: Option<IrValue>,
    /// Text/foreground color token ref (`$color.*`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<IrValue>,
    /// Main-axis distribution override (used by layout classes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub justify: Option<IrValue>,
    /// Line height (`$number.*` token or literal).
    #[serde(
        rename = "line-height",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub line_height: Option<IrValue>,
    /// Opacity (`$number.*` token or literal 0-1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opacity: Option<IrValue>,
    /// Corner radius (`$radius.*` dimension token).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<IrValue>,
    /// Canvas-drawn scrollbar styling.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scrollbar: Option<IrValue>,
    /// Shadow composite token ref (`$shadow.*`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow: Option<IrValue>,
    /// Typography composite token ref (`$type.*`) on text nodes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub typography: Option<IrValue>,
}

impl Style {
    /// True when no style key is set.
    pub fn is_empty(&self) -> bool {
        self.align.is_none()
            && self.background.is_none()
            && self.border.is_none()
            && self.border_color.is_none()
            && self.color.is_none()
            && self.justify.is_none()
            && self.line_height.is_none()
            && self.opacity.is_none()
            && self.radius.is_none()
            && self.scrollbar.is_none()
            && self.shadow.is_none()
            && self.typography.is_none()
    }

    /// Names of the style keys currently set.
    pub fn names(&self) -> Vec<&str> {
        let mut names = Vec::new();
        if self.align.is_some() {
            names.push("align");
        }
        if self.background.is_some() {
            names.push("background");
        }
        if self.border.is_some() {
            names.push("border");
        }
        if self.border_color.is_some() {
            names.push("border-color");
        }
        if self.color.is_some() {
            names.push("color");
        }
        if self.justify.is_some() {
            names.push("justify");
        }
        if self.line_height.is_some() {
            names.push("line-height");
        }
        if self.opacity.is_some() {
            names.push("opacity");
        }
        if self.radius.is_some() {
            names.push("radius");
        }
        if self.scrollbar.is_some() {
            names.push("scrollbar");
        }
        if self.shadow.is_some() {
            names.push("shadow");
        }
        if self.typography.is_some() {
            names.push("typography");
        }
        names
    }

    /// `@props.x` holes held by the style values.
    pub fn holes(&self) -> Vec<&str> {
        self.all_values()
            .filter_map(|v| v.as_str())
            .filter(|s| s.starts_with("@props."))
            .collect()
    }

    fn all_values(&self) -> impl Iterator<Item = &IrValue> {
        [
            &self.align,
            &self.background,
            &self.border,
            &self.border_color,
            &self.color,
            &self.justify,
            &self.line_height,
            &self.opacity,
            &self.radius,
            &self.scrollbar,
            &self.shadow,
            &self.typography,
        ]
        .into_iter()
        .flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json<T: serde::de::DeserializeOwned>(source: &str) -> T {
        serde_json::from_str(source).unwrap()
    }

    #[test]
    fn style_parses_documented_keys() {
        let s: Style = json(
            r#"{
                "background": "$color.surface-raised",
                "border-color": "$color.primary",
                "radius": "$radius.lg",
                "shadow": "$shadow.menu",
                "typography": "$type.body"
            }"#,
        );
        assert_eq!(
            s.background.as_ref().and_then(|v| v.as_str()),
            Some("$color.surface-raised")
        );
        assert_eq!(
            s.border_color.as_ref().and_then(|v| v.as_str()),
            Some("$color.primary")
        );
        assert_eq!(
            s.radius.as_ref().and_then(|v| v.as_str()),
            Some("$radius.lg")
        );
        assert!(s.shadow.is_some() && s.typography.is_some());
        assert_eq!(
            s.names(),
            vec![
                "background",
                "border-color",
                "radius",
                "shadow",
                "typography"
            ]
        );
    }

    #[test]
    fn style_rejects_unknown_keys() {
        // The vocabulary is closed: unknown keys are parse errors, not
        // forward-compatible extras.
        let err =
            serde_json::from_str::<Style>(r#"{"background": "$color.surface", "custom-paint": 1}"#);
        assert!(err.is_err(), "unknown style key must not parse: {err:?}");
    }

    #[test]
    fn empty_style_is_omitted_shape() {
        let s = Style::default();
        assert!(s.is_empty());
        assert_eq!(serde_json::to_string(&s).unwrap(), "{}");
    }

    #[test]
    fn style_captures_holes_and_round_trips() {
        let s: Style = json(r#"{"background": "@props.bg", "color": "$color.text"}"#);
        assert_eq!(s.holes(), vec!["@props.bg"]);
        let text = serde_json::to_string(&s).unwrap();
        let back: Style = serde_json::from_str(&text).unwrap();
        assert_eq!(s, back);
    }

    #[test]
    fn border_composite_with_per_side_sides_round_trips() {
        // The border composite is an IrValue map (validated at
        // presentation time, not by serde): a literal composite carrying
        // the optional `sides` per-side width overrides parses and
        // serializes unchanged.
        let s: Style = json(
            r##"{
                "border": {
                    "color": "#d8dee6",
                    "width": "0px",
                    "style": "solid",
                    "sides": { "bottom": { "width": "1px" } }
                }
            }"##,
        );
        let border = s.border.as_ref().expect("border");
        let IrValue::Map(map) = border else {
            panic!("border must be a composite map");
        };
        assert!(map.contains_key("sides"));
        let text = serde_json::to_string(&s).unwrap();
        let back: Style = serde_json::from_str(&text).unwrap();
        assert_eq!(s, back);
        assert_eq!(back.names(), vec!["border"]);
    }
}
