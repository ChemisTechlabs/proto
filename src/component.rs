//! Custom components: the registry document and the component itself.
//!
//! Reference: docs/ir-components.md (def rules), docs/ir-project.md §6
//! (directory scan), docs/ir.md Formats (root kind tag).

use crate::node::Node;
use crate::values::{IrValue, SchemaVersion};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A registry file (`components/*.ron`, or the frame-local `components` map):
/// a version + a keyed map `id -> component`.
///
/// The id is the map key — short, un-namespaced; the SurrealDB record id
/// (`component:<id>`) is derived on ingest. Uniqueness is structural: a
/// duplicated id across files is a load error. `schema_version` is per file;
/// all components in a batch migrate together.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComponentRegistry {
    pub schema_version: SchemaVersion,
    pub components: BTreeMap<String, Component>,
}

/// A custom component: prop schema plus root node, built from primitives.
///
/// Metadata (`title`, `description`, `usage`) is generic and travels with the
/// component (template sharing); the design system page inherits it
/// (docs/ir-project.md §7). `variations` are the official presets, validated
/// against `props_schema` at load.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Component {
    /// Display title; inherited by the design system entry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Generic description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Generic usage guidance.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<String>,
    /// The component's public API: prop name -> type expression
    /// (e.g. `"string"`, `"enum(primary, secondary, ghost)"`). Required —
    /// implicit schemas are rejected (docs/ir-components.md).
    pub props_schema: BTreeMap<String, String>,
    /// Official presets; map id -> preset (id is the address, order is not data).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub variations: BTreeMap<String, Variation>,
    /// Root node; conventionally `id: "self"` (replaced by the instance id).
    pub root: Node,
}

/// A named preset of a component: documentation plus a props bundle.
///
/// Shared by the component's official `variations` and the design system
/// entry's extra per-project demos. Props are validated against
/// `props_schema` at load.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Variation {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub props: BTreeMap<String, IrValue>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Document;

    fn example(path: &str) -> String {
        std::fs::read_to_string(format!("{}/examples/{}", env!("CARGO_MANIFEST_DIR"), path))
            .unwrap()
    }

    #[test]
    fn parses_custom_button_registry() {
        let doc: Document =
            crate::ron_parse(&example("full-project/components/custom_button.ron")).unwrap();
        let Document::ComponentRegistry(reg) = doc else {
            panic!("expected ComponentRegistry");
        };
        assert_eq!(reg.schema_version.0, "1.0.0");
        let c = reg.components.get("custom_button").unwrap();
        assert_eq!(c.title.as_deref(), Some("Button"));
        assert!(c.usage.as_deref().unwrap().contains("primary action"));
        assert_eq!(
            c.props_schema.get("variant").unwrap(),
            "enum(primary, secondary, ghost)"
        );
        // variations: map id -> preset
        assert_eq!(c.variations.len(), 3);
        let primary = c.variations.get("primary").unwrap();
        assert_eq!(primary.title.as_deref(), Some("Primary"));
        assert_eq!(
            primary.props.get("label"),
            Some(&IrValue::Str("Continue".into()))
        );
        // root: primitive + @props holes
        assert_eq!(c.root.id, "self");
        assert_eq!(c.root.kind, "button");
        assert_eq!(
            c.root.props.get("label"),
            Some(&IrValue::Str("@props.label".into()))
        );
        assert_eq!(
            c.root.events.get("on_press"),
            Some(&"@events.on_press".to_string())
        );
    }

    #[test]
    fn parses_radio_option_registry() {
        let doc: Document =
            crate::ron_parse(&example("full-project/components/radio_option.ron")).unwrap();
        let Document::ComponentRegistry(reg) = doc else {
            panic!("expected ComponentRegistry");
        };
        let c = reg.components.get("radio_option").unwrap();
        assert_eq!(c.root.kind, "radio");
        assert_eq!(c.root.children.len(), 2);
        assert_eq!(c.root.children[0].id, "dot");
        // state layer reaches the subtree by id (full form)
        let states = &c.root.states;
        assert_eq!(states.len(), 2);
        assert!(matches!(
            states.get("checked"),
            Some(crate::node::StateLayer::Full { .. })
        ));
    }

    #[test]
    fn parses_and_validates_registry_with_component_dependency() {
        // Two components in one registry file; form_field's body references
        // primary_button (component -> component dependency, resolved inside
        // the same file).
        let source = r#"ComponentRegistry(
            schema_version: "1.0.0",
            components: {
                "primary_button": (
                    props_schema: { "label": "string",
                                    "variant": "enum(primary, secondary, ghost)" },
                    root: ( id: "self", type: "button",
                            props: { "label": "@props.label", "variant": "@props.variant" },
                            a11y: ( label: "@props.label" ),
                            events: { "on_press": "@events.on_press" } ),
                ),
                "form_field": (
                    props_schema: { "label": "string" },
                    root: ( id: "self", type: "container",
                            props: { "layout": "column", "gap": "$space.1", "padding": "$space.3" },
                            children: [
                                ( id: "label", type: "text", props: { "content": "@props.label" } ),
                                ( id: "submit", type: "primary_button",
                                  props: { "label": "Send", "variant": "primary" },
                                  events: { "on_press": "@events.on_submit" } ),
                            ] ),
                ),
            },
        )"#;
        let doc: Document = crate::ron_parse(source).unwrap();
        crate::validate(&doc).unwrap_or_else(|e| panic!("registry dependency: {e:#?}"));
        let Document::ComponentRegistry(reg) = doc else {
            panic!("expected ComponentRegistry");
        };
        assert_eq!(reg.components.len(), 2);
        let form_field = reg.components.get("form_field").unwrap();
        let submit = form_field
            .root
            .children
            .iter()
            .find(|n| n.id == "submit")
            .unwrap();
        // component -> component reference: child type is another component id
        assert_eq!(submit.kind, "primary_button");
        assert_eq!(
            submit.props.get("variant"),
            Some(&IrValue::Str("primary".into()))
        );
    }

    #[test]
    fn registry_rejects_unknown_field() {
        let err = crate::ron_parse::<ComponentRegistry>(
            r#"ComponentRegistry( schema_version: "1.0.0", bogus: 1, components: {} )"#,
        );
        assert!(err.is_err());
    }

    #[test]
    fn variation_minimal_is_props_only() {
        // Design-system entry variation form: only props.
        let v: Variation = crate::ron_parse(r#"( props: { "label": "Ativo" } )"#).unwrap();
        assert_eq!(v.title, None);
        assert_eq!(v.props.get("label"), Some(&IrValue::Str("Ativo".into())));
    }
}
