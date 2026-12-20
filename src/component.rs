//! Custom components: the registry document and the component itself.
//!
//! Reference: docs/ir-components.md (def rules), docs/ir-project.md §6
//! (directory scan), docs/ir.md Formats (root kind tag).

use crate::node::Node;
use crate::values::{IrValue, SchemaVersion};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A registry file (`components/*.json`, or the frame-local `components` map):
/// a version + a keyed map `id -> component`.
///
/// The id is the map key — short, un-namespaced; the SurrealDB record id
/// (`component:<id>`) is derived on ingest. Uniqueness is structural: a
/// duplicated id across files is a load error. The IR dialect version is
/// centralized at the project root (`project.json`); a registry may still
/// carry its own `schema_version`, gated when present.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ComponentRegistry {
    /// IR dialect version; absent = inherits the project's `schema_version`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema_version: Option<SchemaVersion>,
    /// Component definitions of this registry file, keyed by id.
    pub components: BTreeMap<String, Component>,
}

/// A custom component: prop schema plus root node, built from primitives.
///
/// Metadata (`title`, `description`, `usage`) is generic and travels with the
/// component (template sharing); the design system page inherits it
/// (docs/ir-project.md §7). `variations` are the official presets, validated
/// against `props_schema` at load.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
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
    /// User-facing visibility: listed in the components palette/list and the
    /// design-system component listings. Default `true` (explicit creation
    /// implies listed; opt-out hides). Visibility only — resolution by name
    /// and instances are unaffected (`listed: false` still resolves).
    #[serde(default = "default_listed", skip_serializing_if = "is_default_listed")]
    pub listed: bool,
    /// The component's public API: prop name -> type expression
    /// (e.g. `"string"`, `"enum(primary, secondary, ghost)"`). Required —
    /// implicit schemas are rejected (docs/ir-components.md).
    pub props_schema: BTreeMap<String, String>,
    /// The component's event contract: event name -> one-line payload
    /// description (e.g. `"on_press" -> "No payload; fired on press."`).
    /// `@events.x` holes in the body must be declared here, and a component
    /// instance's `events` keys must be within this map (docs/ir-data-events.md
    /// §2: composites expose their own event names, forwarded to composing
    /// primitives via `@events.x`). Default empty.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub events: BTreeMap<String, String>,
    /// Official presets; map id -> preset (id is the address, order is not data).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub variations: BTreeMap<String, Variation>,
    /// Root node; conventionally `id: "self"` (replaced by the instance id).
    pub root: Node,
}

/// Serde default for `Component.listed` (opt-out flag: default true).
fn default_listed() -> bool {
    true
}

/// Skip serializing `Component.listed` when it holds the default (true),
/// keeping files minimal.
fn is_default_listed(listed: &bool) -> bool {
    *listed
}

/// A named preset of a component: documentation plus a props bundle.
///
/// Shared by the component's official `variations` and the design system
/// entry's extra per-project demos. Props are validated against
/// `props_schema` at load.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Variation {
    /// Display title of the preset for the design system page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Description of the preset shown on the design system page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Preset prop values, validated against the component's `props_schema`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub props: BTreeMap<String, IrValue>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Document;

    const CUSTOM_BUTTON_JSON: &str = r##"{"ComponentRegistry":{"schema_version":"1.0.0","components":{"custom_button":{"title":"Button","description":"Filled button for a single primary action per frame.","usage":"One primary action per frame; ghost variant for tertiary actions.","props_schema":{"label":"string","variant":"enum(primary, secondary, ghost)"},"events":{"on_press":"No payload; fired when the button is pressed."},"variations":{"ghost":{"title":"Ghost","description":"Tertiary, text-only look.","props":{"label":"Skip","variant":"ghost"}},"primary":{"title":"Primary","description":"Default filled action.","props":{"label":"Continue","variant":"primary"}},"secondary":{"title":"Secondary","description":"Outlined cancel action.","props":{"label":"Cancel","variant":"secondary"}}},"root":{"id":"self","type":"button","props":{"button":{"label":"@props.label","variant":"@props.variant"}},"class":["btn"],"states":{"hover":{"background":"$color.primary-hover"},"pressed":{"background":"$color.primary-pressed"}},"events":{"on_press":"@events.on_press"},"a11y":{"label":"@props.label"}}}}}}"##;
    const RADIO_OPTION_JSON: &str = r##"{"ComponentRegistry":{"schema_version":"1.0.0","components":{"radio_option":{"title":"Radio option","description":"Radio row with dot and label.","usage":"Groups: same group + same two-way binding path per instance.","props_schema":{"group":"string","label":"string","value":"string"},"events":{"on_change":"The radio's own `value` prop when the option is selected."},"variations":{"plain":{"title":"Plain","description":"Unchecked default.","props":{"group":"plan","label":"Pro","value":"pro"}},"selected":{"title":"Selected","description":"Checked look.","props":{"group":"plan","label":"Free","value":"free"}}},"root":{"id":"self","type":"radio","props":{"radio":{"gap":"$space.2","group":"@props.group","layout":"row","padding":"$space.1","value":"@props.value"}},"states":{"checked":{"style":{"border-color":"$color.primary"},"nodes":{"dot":{"style":{"background":"$color.primary"}}}},"hover":{"background":"$color.surface-hover"}},"events":{"on_change":"@events.on_change"},"a11y":{"label":"@props.label","role":"radio"},"children":[{"id":"dot","type":"container","props":{"container":{"height":"$size.4","width":"$size.4"}},"style":{"border":"$border.radio","radius":"$radius.full"}},{"id":"label","type":"text","props":{"text":{"content":"@props.label"}}}]}}}}}"##;

    #[test]
    fn parses_custom_button_registry() {
        let doc: Document = Document::from_json(CUSTOM_BUTTON_JSON).unwrap();
        let Document::ComponentRegistry(reg) = doc else {
            panic!("expected ComponentRegistry");
        };
        assert_eq!(
            reg.schema_version.as_ref().map(|v| v.0.as_str()),
            Some("1.0.0")
        );
        let c = reg.components.get("custom_button").unwrap();
        assert_eq!(c.title.as_deref(), Some("Button"));
        assert!(c.usage.as_deref().unwrap().contains("primary action"));
        assert_eq!(
            c.props_schema.get("variant").unwrap(),
            "enum(primary, secondary, ghost)"
        );
        // events: the component's event contract (Wave 3D1b B3)
        assert_eq!(
            c.events.get("on_press").map(|s| s.as_str()),
            Some("No payload; fired when the button is pressed.")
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
        let crate::primitives::Props::Primitive(crate::primitives::PrimitiveProps::Button(b)) =
            &c.root.props
        else {
            panic!("expected typed button props, got {:?}", c.root.props);
        };
        assert_eq!(b.label.as_ref().unwrap().hole(), Some("@props.label"));
        assert_eq!(
            c.root.events.get("on_press"),
            Some(&"@events.on_press".to_string())
        );
    }

    #[test]
    fn parses_radio_option_registry() {
        let doc: Document = Document::from_json(RADIO_OPTION_JSON).unwrap();
        let Document::ComponentRegistry(reg) = doc else {
            panic!("expected ComponentRegistry");
        };
        let c = reg.components.get("radio_option").unwrap();
        assert_eq!(c.root.kind, "radio");
        assert_eq!(c.root.children.len(), 2);
        assert_eq!(c.root.children[0].id, "dot");
        assert_eq!(
            c.events.get("on_change").map(|s| s.as_str()),
            Some("The radio's own `value` prop when the option is selected.")
        );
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
        // the same file). Both declare the events their bodies forward
        // through `@events.x` holes (Wave 3D1b B3).
        let source = r#"{
            "ComponentRegistry": {
                "schema_version": "1.0.0",
                "components": {
                    "primary_button": {
                        "props_schema": { "label": "string",
                                            "variant": "enum(primary, secondary, ghost)" },
                        "events": { "on_press": "No payload; fired on press." },
                        "root": { "id": "self", "type": "button",
                                  "props": { "button": { "label": "@props.label", "variant": "@props.variant" } },
                                  "a11y": { "label": "@props.label" },
                                  "events": { "on_press": "@events.on_press" } }
                    },
                    "form_field": {
                        "props_schema": { "label": "string" },
                        "events": { "on_submit": "The entered text." },
                        "root": { "id": "self", "type": "container",
                                  "props": { "container": { "layout": "column", "gap": "$space.1", "padding": "$space.3" } },
                                  "children": [
                                      { "id": "label", "type": "text", "props": { "text": { "content": "@props.label" } } },
                                      { "id": "submit", "type": "primary_button",
                                        "props": { "label": "Send", "variant": "primary" },
                                        "events": { "on_press": "@events.on_submit" } }
                                  ] }
                    }
                }
            }
        }"#;
        let doc: Document = serde_json::from_str(source).unwrap();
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
            submit.props.as_component_map().unwrap().get("variant"),
            Some(&IrValue::Str("primary".into()))
        );
    }

    #[test]
    fn registry_rejects_unknown_field() {
        let err = serde_json::from_str::<ComponentRegistry>(
            r#"{ "schema_version": "1.0.0", "bogus": 1, "components": {} }"#,
        );
        assert!(err.is_err());
    }

    #[test]
    fn variation_minimal_is_props_only() {
        // Design-system entry variation form: only props.
        let v: Variation = serde_json::from_str(r#"{ "props": { "label": "Active" } }"#).unwrap();
        assert_eq!(v.title, None);
        assert_eq!(v.props.get("label"), Some(&IrValue::Str("Active".into())));
    }

    #[test]
    fn events_field_is_optional_and_round_trips() {
        // Absent events default to empty and are omitted on write.
        let c: Component = serde_json::from_str(
            r#"{ "props_schema": { "label": "string" },
                 "root": { "id": "self", "type": "container" } }"#,
        )
        .unwrap();
        assert!(c.events.is_empty());
        let json = serde_json::to_string(&c).unwrap();
        assert!(!json.contains("events"), "got: {json}");

        // Present events parse and round-trip.
        let c: Component = serde_json::from_str(
            r#"{ "props_schema": {}, "events": { "on_select": "The picked date." },
                 "root": { "id": "self", "type": "container" } }"#,
        )
        .unwrap();
        assert_eq!(
            c.events.get("on_select").map(|s| s.as_str()),
            Some("The picked date.")
        );
        let json = serde_json::to_string(&c).unwrap();
        let back: Component = serde_json::from_str(&json).unwrap();
        assert_eq!(c, back);
    }

    #[test]
    fn listed_defaults_true_and_round_trips() {
        // Absent listed defaults to true and is omitted on write (opt-out flag).
        let c: Component = serde_json::from_str(
            r#"{ "props_schema": { "label": "string" },
                 "root": { "id": "self", "type": "container" } }"#,
        )
        .unwrap();
        assert!(c.listed);
        let json = serde_json::to_string(&c).unwrap();
        assert!(!json.contains("listed"), "got: {json}");

        // Explicit opt-out parses and round-trips.
        let c: Component = serde_json::from_str(
            r#"{ "props_schema": {}, "listed": false,
                 "root": { "id": "self", "type": "container" } }"#,
        )
        .unwrap();
        assert!(!c.listed);
        let json = serde_json::to_string(&c).unwrap();
        assert!(json.contains("\"listed\":false"), "got: {json}");
        let back: Component = serde_json::from_str(&json).unwrap();
        assert_eq!(c, back);

        // Explicit true parses but is omitted on write (it is the default).
        let c: Component = serde_json::from_str(
            r#"{ "props_schema": {}, "listed": true,
                 "root": { "id": "self", "type": "container" } }"#,
        )
        .unwrap();
        assert!(c.listed);
        let json = serde_json::to_string(&c).unwrap();
        assert!(!json.contains("listed"), "got: {json}");
    }
}
