//! Node envelope: the tree unit of every frame and component root.
//!
//! Reference: docs/ir.md §3 (node envelope), docs/ir-primitives.md §2
//! (per-primitive contracts), docs/ir-data-events.md (data/events/a11y).

use crate::values::IrValue;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Closed primitive vocabulary, two layers (docs/ir-primitives.md §1).
///
/// The node's `type` stays a string in the structs: it may name a primitive
/// **or** a registered component (`radio_option`), resolved at load
/// (frame-local > project > primitives). This enum is the closed vocabulary
/// used by that resolution step; `Page` is the conventional root alias of
/// `container` (docs/ir.md §2), not an extra primitive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeType {
    Page,
    // structural layer
    Container,
    Text,
    Image,
    Overlay,
    // interactive layer
    Button,
    TextInput,
    Select,
    Checkbox,
    Radio,
    Switch,
    Slider,
}

impl NodeType {
    /// snake_case name as written in `type: "..."`.
    pub fn as_str(self) -> &'static str {
        match self {
            NodeType::Page => "page",
            NodeType::Container => "container",
            NodeType::Text => "text",
            NodeType::Image => "image",
            NodeType::Overlay => "overlay",
            NodeType::Button => "button",
            NodeType::TextInput => "text_input",
            NodeType::Select => "select",
            NodeType::Checkbox => "checkbox",
            NodeType::Radio => "radio",
            NodeType::Switch => "switch",
            NodeType::Slider => "slider",
        }
    }
}

impl TryFrom<&str> for NodeType {
    type Error = ();

    fn try_from(s: &str) -> Result<Self, Self::Error> {
        Ok(match s {
            "page" => NodeType::Page,
            "container" => NodeType::Container,
            "text" => NodeType::Text,
            "image" => NodeType::Image,
            "overlay" => NodeType::Overlay,
            "button" => NodeType::Button,
            "text_input" => NodeType::TextInput,
            "select" => NodeType::Select,
            "checkbox" => NodeType::Checkbox,
            "radio" => NodeType::Radio,
            "switch" => NodeType::Switch,
            "slider" => NodeType::Slider,
            _ => return Err(()),
        })
    }
}

/// Capabilities of the closed vocabulary, used by the validation pass
/// (docs/ir.md §3 "Which types accept what").
impl NodeType {
    /// Box primitives take `children`, layout/scroll/spacing props and an
    /// outer `margin`. `page` is the conventional root alias of `container`.
    pub fn is_box(self) -> bool {
        matches!(
            self,
            NodeType::Page
                | NodeType::Container
                | NodeType::Overlay
                | NodeType::Button
                | NodeType::Checkbox
                | NodeType::Radio
                | NodeType::Switch
        )
    }

    /// Leaves reject non-empty `children`.
    pub fn is_leaf(self) -> bool {
        !self.is_box()
    }

    /// The 7 interactive primitives: interaction state layers, a11y label,
    /// per-event payload contracts.
    pub fn is_interactive(self) -> bool {
        matches!(
            self,
            NodeType::Button
                | NodeType::TextInput
                | NodeType::Select
                | NodeType::Checkbox
                | NodeType::Radio
                | NodeType::Switch
                | NodeType::Slider
        )
    }

    /// Interaction state names valid for this type (empty for structural
    /// primitives, where `states` is a validation error).
    pub fn state_names(self) -> &'static [&'static str] {
        match self {
            NodeType::Button => &["hover", "pressed", "focus", "disabled"],
            NodeType::TextInput => &["hover", "focus", "disabled", "invalid"],
            NodeType::Select => &["hover", "pressed", "focus", "disabled", "open"],
            NodeType::Checkbox | NodeType::Radio | NodeType::Switch => &[
                "hover",
                "pressed",
                "focus",
                "disabled",
                "checked",
                "unchecked",
            ],
            NodeType::Slider => &["hover", "focus", "disabled", "dragging"],
            NodeType::Page
            | NodeType::Container
            | NodeType::Text
            | NodeType::Image
            | NodeType::Overlay => &[],
        }
    }

    /// Binding names this type drives **two-way** (UI -> state on the change
    /// event). Every other binding is one-way (docs/ir-data-events.md §1).
    pub fn two_way_bindings(self) -> &'static [&'static str] {
        match self {
            NodeType::TextInput | NodeType::Select | NodeType::Slider | NodeType::Radio => {
                &["value"]
            }
            NodeType::Checkbox | NodeType::Switch => &["checked"],
            _ => &[],
        }
    }

    /// a11y role used when a node omits `role` (docs/ir-data-events.md §3).
    pub fn default_role(self) -> Option<&'static str> {
        match self {
            NodeType::Button => Some("button"),
            NodeType::TextInput => Some("textbox"),
            NodeType::Select => Some("combobox"),
            NodeType::Checkbox => Some("checkbox"),
            NodeType::Radio => Some("radio"),
            NodeType::Switch => Some("switch"),
            NodeType::Slider => Some("slider"),
            NodeType::Page
            | NodeType::Container
            | NodeType::Text
            | NodeType::Image
            | NodeType::Overlay => None,
        }
    }
}

/// One node of the tree. Only `id` and `type` are required; every other
/// field defaults to empty and is omitted when serializing (docs/ir.md §3).
///
/// `type` is a primitive name (snake_case) or a component name. Prop values
/// stay untyped here; the validation pass checks them against the resolved
/// type's prop struct.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
    /// Unique in the document; used for diff, state, patches.
    pub id: String,
    /// Primitive name or component name.
    #[serde(rename = "type")]
    pub kind: String,
    /// Typed by the node type's prop struct; unknown prop = load error.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub props: BTreeMap<String, IrValue>,
    /// Class names; cascade: theme < class styles (in order) < local style.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub class: Vec<String>,
    /// Local style; token refs (`$...`) or literal composites.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub style: BTreeMap<String, IrValue>,
    /// Interaction state layers (interactive primitives only).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub states: BTreeMap<String, StateLayer>,
    /// Named state refs (`@path`); two-way cases per primitive contract.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub bindings: BTreeMap<String, String>,
    /// Named callbacks; value is a Rhai fn name or `@events.x` (component hole).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub events: BTreeMap<String, String>,
    /// `@path` or `fn:name`; no expressions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible: Option<String>,
    /// Declarative iteration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<Repeat>,
    /// Option list of a `select`: data, not rendered nodes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<SelectOptions>,
    /// Accessibility; role defaults from the type, label required on
    /// interactive primitives (validation error, docs/ir-data-events.md §3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub a11y: Option<A11y>,
    /// Free composition on box primitives; leaves reject non-empty children.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Node>,
}

/// Accessibility block. `label` may be a `@props.x` hole inside a component.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct A11y {
    pub label: String,
    /// Defaults from the node type when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
}

/// Declarative iteration: `repeat: ( over: "@data.users", as: "row", key: "id" )`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Repeat {
    /// Data path (`@data.*` or `@props.*` inside a component body).
    pub over: String,
    /// Loop variable name.
    #[serde(rename = "as")]
    pub alias: String,
    /// Stable key field for diffing; optional.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
}

/// One static option item of a `select`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SelectItem {
    pub value: IrValue,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disabled: Option<bool>,
}

/// `select` option list — data, not nodes (docs/ir-primitives.md, `select`).
///
/// Three forms: a plain data ref, a data-driven mapping (optionally with a
/// per-option node `template`), or static inline `items`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SelectOptions {
    /// `options: "@data.plans"` — items are `{ label, value }`.
    Ref(String),
    /// `options: ( over: ..., as: ..., value: ..., label: ..., template: [...] )`
    Mapped {
        /// Data ref source; or `items` as in [`SelectOptions::Inline`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        over: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        items: Option<Vec<SelectItem>>,
        /// Loop variable for the mapping expressions.
        #[serde(rename = "as")]
        alias: String,
        /// Field written into the two-way binding.
        value: String,
        label: String,
        /// Optional disabled mapping (`@c.disabled`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        disabled: Option<String>,
        /// Node tree rendered per option; scope `@<alias>` + `@option.*`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        template: Option<Vec<Node>>,
    },
    /// `options: ( items: [...] )`
    Inline { items: Vec<SelectItem> },
}

/// Interaction state layer, two forms (docs/ir-styles.md §2):
///
/// - sugar: `hover: { "background": ... }` — self only;
/// - full: `( style: {...}, nodes: { "dot": ( style: {...} ) } )` —
///   id-keyed patch reaching the subtree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum StateLayer {
    /// Full form: own style plus id-keyed patches into the subtree.
    Full {
        style: BTreeMap<String, IrValue>,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        nodes: BTreeMap<String, NodePatch>,
    },
    /// Sugar form: style entries applied to the node itself.
    Sugar(BTreeMap<String, IrValue>),
}

/// Id-keyed node patch used by state layers, frame states, and breakpoints.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodePatch {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub props: BTreeMap<String, IrValue>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub style: BTreeMap<String, IrValue>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn node_type_round_trips_names() {
        for name in [
            "page",
            "container",
            "text",
            "image",
            "overlay",
            "button",
            "text_input",
            "select",
            "checkbox",
            "radio",
            "switch",
            "slider",
        ] {
            let t = NodeType::try_from(name).unwrap();
            assert_eq!(t.as_str(), name);
        }
        assert!(NodeType::try_from("date_picker").is_err());
    }

    #[test]
    fn node_parses_minimal_and_full() {
        // Minimal: only id + type.
        let n: Node = crate::ron_parse("( id: \"root\", type: \"page\" )").unwrap();
        assert_eq!(n.id, "root");
        assert_eq!(n.kind, "page");
        assert!(n.props.is_empty() && n.children.is_empty());

        // Full: docs/ir-primitives.md button example.
        let n: Node = crate::ron_parse(
            r#"( id: "save", type: "button",
                 props: { "label": "Save", "variant": "primary" },
                 class: ["btn"],
                 events: { "on_press": "save_form" },
                 a11y: ( label: "Save", role: "button" ),
                 children: [] )"#,
        )
        .unwrap();
        assert_eq!(n.kind, "button");
        assert_eq!(n.class, vec!["btn"]);
        assert_eq!(n.events.get("on_press").unwrap(), "save_form");
        assert_eq!(n.a11y.as_ref().unwrap().role.as_deref(), Some("button"));
    }

    #[test]
    fn node_rejects_unknown_field() {
        let err = crate::ron_parse::<Node>(r#"( id: "x", type: "text", bogus: true )"#);
        assert!(err.is_err());
    }

    #[test]
    fn state_layer_sugar_and_full() {
        // Sugar: style entries applied to self.
        let l: StateLayer =
            crate::ron_parse(r#"{ "background": "$color.primary.hover" }"#).unwrap();
        assert!(matches!(l, StateLayer::Sugar(_)));

        // Full: own style + id-keyed subtree patch (radio_option.ron "checked").
        let l: StateLayer = crate::ron_parse(
            r#"( style: { "border-color": "$color.primary" },
                 nodes: { "dot": ( style: { "background": "$color.primary" } ) } )"#,
        )
        .unwrap();
        match l {
            StateLayer::Full { style, nodes } => {
                assert_eq!(
                    style.get("border-color"),
                    Some(&IrValue::Str("$color.primary".into()))
                );
                let dot = nodes.get("dot").unwrap();
                assert_eq!(
                    dot.style.get("background"),
                    Some(&IrValue::Str("$color.primary".into()))
                );
            }
            other => panic!("expected Full, got {other:?}"),
        }
    }

    #[test]
    fn select_options_three_forms() {
        // 1. plain data ref.
        let o: SelectOptions = crate::ron_parse(r#""@data.plans""#).unwrap();
        assert_eq!(o, SelectOptions::Ref("@data.plans".into()));

        // 2. static inline items.
        let o: SelectOptions = crate::ron_parse(
            r#"( items: [ ( value: "br", label: "Brasil" ),
                         ( value: "pt", label: "Portugal", disabled: true ) ] )"#,
        )
        .unwrap();
        match o {
            SelectOptions::Inline { items } => {
                assert_eq!(items.len(), 2);
                assert_eq!(items[1].disabled, Some(true));
            }
            other => panic!("expected Inline, got {other:?}"),
        }

        // 3. data-driven with field mapping and custom template (settings.ron).
        let o: SelectOptions = crate::ron_parse(
            r#"( over: "@data", as: "c", value: "@c.code", label: "@c.name",
                 template: [ ( id: "opt-row", type: "container" ) ] )"#,
        )
        .unwrap();
        match o {
            SelectOptions::Mapped {
                over,
                alias,
                value,
                template,
                ..
            } => {
                assert_eq!(over.as_deref(), Some("@data"));
                assert_eq!(alias, "c");
                assert_eq!(value, "@c.code");
                assert_eq!(template.as_ref().unwrap()[0].id, "opt-row");
            }
            other => panic!("expected Mapped, got {other:?}"),
        }
    }

    #[test]
    fn repeat_parses() {
        let r: Repeat =
            crate::ron_parse(r#"( over: "@data.users", as: "row", key: "id" )"#).unwrap();
        assert_eq!(r.over, "@data.users");
        assert_eq!(r.alias, "row");
        assert_eq!(r.key.as_deref(), Some("id"));

        // key optional.
        let r: Repeat = crate::ron_parse(r#"( over: "@g.links", as: "l" )"#).unwrap();
        assert_eq!(r.key, None);
    }

    #[test]
    fn capability_layers_partition_the_vocabulary() {
        // Boxes: page, container, overlay, the two toggle boxes, radio, button.
        let boxes = [
            NodeType::Page,
            NodeType::Container,
            NodeType::Overlay,
            NodeType::Button,
            NodeType::Checkbox,
            NodeType::Radio,
            NodeType::Switch,
        ];
        for t in boxes {
            assert!(t.is_box(), "{t:?} should be a box");
            assert!(!t.is_leaf(), "{t:?} should not be a leaf");
        }

        // Leaves: text, image, text_input, select, slider.
        let leaves = [
            NodeType::Text,
            NodeType::Image,
            NodeType::TextInput,
            NodeType::Select,
            NodeType::Slider,
        ];
        for t in leaves {
            assert!(t.is_leaf(), "{t:?} should be a leaf");
            assert!(!t.is_box(), "{t:?} should not be a box");
        }

        // Interactive: the 7 with behaviour contracts; `overlay` is not one of
        // them (its `on_dismiss` has no payload contract and it exposes no
        // interaction states — docs/ir-primitives.md).
        for t in leaves.iter().chain(&boxes) {
            let expected = matches!(
                t,
                NodeType::Button
                    | NodeType::TextInput
                    | NodeType::Select
                    | NodeType::Checkbox
                    | NodeType::Radio
                    | NodeType::Switch
                    | NodeType::Slider
            );
            assert_eq!(t.is_interactive(), expected, "{t:?}");
        }
        assert!(!NodeType::Overlay.is_interactive());
    }

    #[test]
    fn state_names_and_roles_follow_the_reference() {
        assert_eq!(
            NodeType::Button.state_names(),
            &["hover", "pressed", "focus", "disabled"]
        );
        assert_eq!(
            NodeType::TextInput.state_names(),
            &["hover", "focus", "disabled", "invalid"]
        );
        assert!(NodeType::Checkbox.state_names().contains(&"checked"));
        assert!(NodeType::Slider.state_names().contains(&"dragging"));
        assert!(NodeType::Container.state_names().is_empty());
        assert!(NodeType::Text.state_names().is_empty());
        assert!(NodeType::Overlay.state_names().is_empty());

        assert_eq!(NodeType::Button.default_role(), Some("button"));
        assert_eq!(NodeType::TextInput.default_role(), Some("textbox"));
        assert_eq!(NodeType::Select.default_role(), Some("combobox"));
        assert_eq!(NodeType::Slider.default_role(), Some("slider"));
        assert_eq!(NodeType::Container.default_role(), None);

        // Two-way bindings: the six listed combinations only.
        assert_eq!(NodeType::TextInput.two_way_bindings(), &["value"]);
        assert_eq!(NodeType::Radio.two_way_bindings(), &["value"]);
        assert_eq!(NodeType::Switch.two_way_bindings(), &["checked"]);
        assert!(NodeType::Button.two_way_bindings().is_empty());
        assert!(NodeType::Container.two_way_bindings().is_empty());
    }
}
