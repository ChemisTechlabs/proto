//! Node envelope: the tree unit of every frame and component root.
//!
//! JSON is the only format (docs/ir.md Formats). `props` is typed
//! ([`crate::primitives::Props`], tagged by primitive name for primitives, a
//! map for component instances) and `style` is a [`Style`] struct with every
//! used style key as an optional field — both documented as named optional
//! properties in the combined schema (`schemas/ir.schema.json`).
//!
//! Reference: docs/ir.md §3 (node envelope), docs/ir-primitives.md §2
//! (per-primitive contracts), docs/ir-data-events.md (data/events/a11y).

use crate::primitives::{PrimitiveProps, Props};
use crate::style::Style;
use crate::values::IrValue;
use schemars::JsonSchema;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};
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
/// `type` is a primitive name (snake_case, the closed vocabulary of
/// [`NodeType`]) or a component name; `props` is typed accordingly
/// ([`Props`]).
///
/// Parsing is stricter than the derived schema: the manual [`Deserialize`]
/// impl dispatches `props` on `type` — a primitive node's props must be the
/// single-key tagged object matching its type, a component instance's props
/// are always a map — while the derived [`JsonSchema`] stays a structural
/// superset (the untagged [`Props`] shape space). The schema documents the
/// shape space; the parser enforces the type-directed contract.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Node {
    /// Unique in the document; used for diff, state, patches.
    pub id: String,
    /// Primitive name or component name.
    #[serde(rename = "type")]
    pub kind: String,
    /// Primitive: tagged by the primitive name (`{"button": {...}}`);
    /// component instance: a map validated against `props_schema`.
    #[serde(default, skip_serializing_if = "Props::is_empty")]
    pub props: Props,
    /// Class names; cascade: theme < class styles (in order) < local style.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub class: Vec<String>,
    /// Local style; token refs (`$...`) or literal composites.
    #[serde(default, skip_serializing_if = "Style::is_empty")]
    pub style: Style,
    /// Interaction state layers (interactive primitives only).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub states: BTreeMap<String, StateLayer>,
    /// Named state refs (`@path`); two-way cases per primitive contract.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub bindings: BTreeMap<String, String>,
    /// Named callbacks. Two spellings: a bare Rhai fn name (`save_form`),
    /// resolved in the function scope, or an `@events.x` hole inside a
    /// component body that the instance fills — the `@events.` prefix marks
    /// the hole so it is never mistaken for a fn name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub events: BTreeMap<String, String>,
    /// Two spellings, no expressions: `@path` (a state ref) or `fn:name` (a
    /// named Rhai fn) — the `fn:` prefix distinguishes a function reference
    /// from a state path.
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

/// Mirror of [`Node`] used only by its manual [`Deserialize`] impl: `props`
/// stays a raw JSON value so it can be dispatched on `type` once the
/// envelope is read. Keep in sync with `Node`'s fields.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct NodeFields {
    id: String,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default, deserialize_with = "de_raw_props")]
    props: Option<serde_json::Value>,
    #[serde(default)]
    class: Vec<String>,
    #[serde(default)]
    style: Style,
    #[serde(default)]
    states: BTreeMap<String, StateLayer>,
    #[serde(default)]
    bindings: BTreeMap<String, String>,
    #[serde(default)]
    events: BTreeMap<String, String>,
    #[serde(default)]
    visible: Option<String>,
    #[serde(default)]
    repeat: Option<Repeat>,
    #[serde(default)]
    options: Option<SelectOptions>,
    #[serde(default)]
    a11y: Option<A11y>,
    #[serde(default)]
    children: Vec<Node>,
}

/// Read a present `props` key as a raw JSON value. `null` stays `Some(null)`
/// so it remains a parse error downstream instead of collapsing to absent.
fn de_raw_props<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<serde_json::Value>, D::Error> {
    serde_json::Value::deserialize(deserializer).map(Some)
}

impl<'de> Deserialize<'de> for Node {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // Buffer `props` raw, read the envelope (including `type`), then
        // dispatch props on the type: content-based sniffing cannot tell a
        // component map `{"text": "hello"}` from tagged text props.
        let fields = NodeFields::deserialize(deserializer)?;
        let props = match fields.props {
            None => Props::default(),
            Some(raw) => {
                parse_node_props(&fields.id, &fields.kind, raw).map_err(D::Error::custom)?
            }
        };
        Ok(Node {
            id: fields.id,
            kind: fields.kind,
            props,
            class: fields.class,
            style: fields.style,
            states: fields.states,
            bindings: fields.bindings,
            events: fields.events,
            visible: fields.visible,
            repeat: fields.repeat,
            options: fields.options,
            a11y: fields.a11y,
            children: fields.children,
        })
    }
}

/// Parse a node's raw `props` value, dispatched on the node `type`
/// (docs/ir.md §3).
///
/// - primitive `type`: props must be an object with exactly one key, equal
///   to the type name, holding that primitive's typed props struct (`page`
///   reads as `ContainerProps` wrapped in [`PrimitiveProps::Page`]);
/// - component `type`: props parse as a free map (validated against
///   `props_schema` at validation time) — a single-key map whose key happens
///   to be a primitive name is a component map, not tagged props.
///
/// Any other shape (multi-key, key mismatch, inner parse failure) is a parse
/// error naming the node id and type.
fn parse_node_props(id: &str, kind: &str, raw: serde_json::Value) -> Result<Props, String> {
    if NodeType::try_from(kind).is_ok() {
        let valid_shape = raw
            .as_object()
            .map(|obj| obj.len() == 1 && obj.contains_key(kind))
            .unwrap_or(false);
        if !valid_shape {
            return Err(format!(
                "node `{id}` (type `{kind}`): props must be an object with exactly one key, \"{kind}\""
            ));
        }
        PrimitiveProps::deserialize(raw)
            .map(Props::Primitive)
            .map_err(|err| format!("node `{id}` (type `{kind}`): invalid props: {err}"))
    } else {
        BTreeMap::<String, IrValue>::deserialize(raw)
            .map(Props::Component)
            .map_err(|err| {
                format!("node `{id}` (type `{kind}`): invalid component props map: {err}")
            })
    }
}

/// Accessibility block. `label` may be a `@props.x` hole inside a component.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct A11y {
    /// Required accessible label of interactive primitives.
    pub label: String,
    /// Defaults from the node type when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
}

/// Declarative iteration: `{ "repeat": { "over": "@data.users", "as": "row", "key": "id" } }`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Repeat {
    /// Data path (`@data.*` or `@props.*` inside a component body).
    pub over: String,
    /// Loop variable name.
    #[serde(rename = "as")]
    pub alias: String,
    /// Stable key field for diffing and native-list export; required.
    pub key: String,
}

/// One static option item of a `select`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SelectItem {
    /// Value written to the binding when the option is selected.
    pub value: IrValue,
    /// Text displayed for this option.
    pub label: String,
    /// When true, the option cannot be selected; defaults to false.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disabled: Option<bool>,
}

/// `select` option list — data, not nodes (docs/ir-primitives.md, `select`).
///
/// Three forms: a plain data ref, a data-driven mapping (optionally with a
/// per-option node `template`), or static inline `items`.
///
/// `deny_unknown_fields` sits on the enum container: serde applies it to
/// each struct variant of an untagged enum, so mixed-shape objects (keys
/// from two forms at once) are parse errors instead of silently dropping
/// keys.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged, deny_unknown_fields)]
pub enum SelectOptions {
    /// `"options": "@data.plans"` — items are `{ label, value }`.
    Ref(String),
    /// `{ "over": ..., "as": ..., "value": ..., "label": ..., "template": [...] }`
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
    /// `{ "items": [...] }`
    Inline { items: Vec<SelectItem> },
}

/// Interaction state layer, two forms (docs/ir-styles.md §2):
///
/// - sugar: `{ "hover": { "background": ... } }` — self only;
/// - full: `{ "style": {...}, "nodes": { "dot": { "style": {...} } } }` —
///   id-keyed patch reaching the subtree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum StateLayer {
    /// Full form: own style plus id-keyed patches into the subtree.
    Full {
        style: Style,
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        nodes: BTreeMap<String, NodePatch>,
    },
    /// Sugar form: style entries applied to the node itself.
    Sugar(Style),
}

/// Id-keyed node patch used by state layers, frame states, and breakpoints.
/// A patch is a partial overlay applied on top of the node at runtime, so
/// `props`/`style` are the typed partial shapes (all fields optional).
///
/// A patch has no `type` field to dispatch on, so `props` disambiguation is
/// content-based ([`Props`]'s own `Deserialize`: a single-key object whose
/// key is a primitive name parses as tagged primitive props, anything else as
/// a component map) and is checked against the target node's type at
/// validation time (a later wave implements that check).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NodePatch {
    /// Partial props overlay merged on top of the node's own props.
    #[serde(default, skip_serializing_if = "Props::is_empty")]
    pub props: Props,
    /// Partial style overlay merged on top of the node's own style.
    #[serde(default, skip_serializing_if = "Style::is_empty")]
    pub style: Style,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::primitives::PrimitiveProps;

    fn json<T: serde::de::DeserializeOwned>(source: &str) -> T {
        serde_json::from_str(source).unwrap()
    }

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
        let n: Node = json(r#"{ "id": "root", "type": "page" }"#);
        assert_eq!(n.id, "root");
        assert_eq!(n.kind, "page");
        assert!(n.props.is_empty() && n.children.is_empty());

        // Full: docs/ir-primitives.md button example.
        let n: Node = json(
            r#"{ "id": "save", "type": "button",
                 "props": { "button": { "label": "Save", "variant": "primary" } },
                 "class": ["btn"],
                 "events": { "on_press": "save_form" },
                 "a11y": { "label": "Save", "role": "button" },
                 "children": [] }"#,
        );
        assert_eq!(n.kind, "button");
        assert_eq!(n.class, vec!["btn"]);
        assert_eq!(n.events.get("on_press").unwrap(), "save_form");
        assert_eq!(n.a11y.as_ref().unwrap().role.as_deref(), Some("button"));
        assert!(matches!(
            &n.props,
            Props::Primitive(PrimitiveProps::Button(_))
        ));
    }

    #[test]
    fn node_rejects_unknown_field() {
        let err = serde_json::from_str::<Node>(r#"{ "id": "x", "type": "text", "bogus": true }"#);
        assert!(err.is_err());
    }

    #[test]
    fn component_instance_props_stay_a_map() {
        let n: Node = json(
            r#"{ "id": "b", "type": "custom_button", "props": { "label": "Continue", "variant": "primary" } }"#,
        );
        let Some(map) = n.props.as_component_map() else {
            panic!("expected component props map");
        };
        assert_eq!(map.get("label"), Some(&IrValue::Str("Continue".into())));
    }

    #[test]
    fn state_layer_sugar_and_full() {
        // Sugar: style entries applied to self.
        let l: StateLayer = json(r#"{ "background": "$color.primary.hover" }"#);
        assert!(matches!(l, StateLayer::Sugar(_)));

        // Full: own style + id-keyed subtree patch (radio_option "checked").
        let l: StateLayer = json(
            r#"{ "style": { "border-color": "$color.primary" },
                 "nodes": { "dot": { "style": { "background": "$color.primary" } } } }"#,
        );
        match l {
            StateLayer::Full { style, nodes } => {
                assert_eq!(
                    style.border_color,
                    Some(IrValue::Str("$color.primary".into()))
                );
                let dot = nodes.get("dot").unwrap();
                assert_eq!(
                    dot.style.background,
                    Some(IrValue::Str("$color.primary".into()))
                );
            }
            other => panic!("expected Full, got {other:?}"),
        }
    }

    #[test]
    fn select_options_three_forms() {
        // 1. plain data ref.
        let o: SelectOptions = json(r#""@data.plans""#);
        assert_eq!(o, SelectOptions::Ref("@data.plans".into()));

        // 2. static inline items.
        let o: SelectOptions = json(
            r#"{ "items": [ { "value": "br", "label": "Brasil" },
                             { "value": "pt", "label": "Portugal", "disabled": true } ] }"#,
        );
        match o {
            SelectOptions::Inline { items } => {
                assert_eq!(items.len(), 2);
                assert_eq!(items[1].disabled, Some(true));
            }
            other => panic!("expected Inline, got {other:?}"),
        }

        // 3. data-driven with field mapping and custom template (settings).
        let o: SelectOptions = json(
            r#"{ "over": "@data", "as": "c", "value": "@c.code", "label": "@c.name",
                 "template": [ { "id": "opt-row", "type": "container" } ] }"#,
        );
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
        let r: Repeat = json(r#"{ "over": "@data.users", "as": "row", "key": "id" }"#);
        assert_eq!(r.over, "@data.users");
        assert_eq!(r.alias, "row");
        assert_eq!(r.key, "id");

        // key is required: a repeat without one is a parse error.
        assert!(serde_json::from_str::<Repeat>(r#"{ "over": "@g.links", "as": "l" }"#).is_err());
        // Unknown keys are rejected.
        assert!(
            serde_json::from_str::<Repeat>(
                r#"{ "over": "@g.links", "as": "l", "key": "id", "bogus": 1 }"#
            )
            .is_err()
        );
    }

    #[test]
    fn node_props_dispatch_on_type() {
        // Every primitive variant parses from its tagged shape, and the tag
        // must equal the node type.
        let cases: [(&str, &str); 12] = [
            ("page", r#"{"page": {"layout": "row"}}"#),
            ("container", r#"{"container": {"gap": "$space.2"}}"#),
            ("text", r#"{"text": {"content": "Hello"}}"#),
            ("image", r#"{"image": {"src": "logo.png", "fit": "cover"}}"#),
            ("overlay", r#"{"overlay": {"dismissible": false}}"#),
            ("button", r#"{"button": {"label": "Save"}}"#),
            ("text_input", r#"{"text_input": {"placeholder": "Email"}}"#),
            ("select", r#"{"select": {"placeholder": "Pick one"}}"#),
            ("checkbox", r#"{"checkbox": {"label": "Accept"}}"#),
            ("radio", r#"{"radio": {"group": "plan", "value": "pro"}}"#),
            ("switch", r#"{"switch": {"label": "Notify"}}"#),
            ("slider", r#"{"slider": {"min": 0}}"#),
        ];
        for (kind, props) in cases {
            let source = format!(r#"{{"id": "n", "type": "{kind}", "props": {props}}}"#);
            let n: Node = json(&source);
            let Props::Primitive(pp) = &n.props else {
                panic!("{kind}: expected primitive props, got {:?}", n.props);
            };
            assert_eq!(pp.kind().as_str(), kind, "{kind}");
        }

        // Component instance: a free map — including a single-key map whose
        // key happens to be a primitive name (the bug this dispatch fixes).
        let n: Node = json(r#"{ "id": "b", "type": "my_comp", "props": { "text": "hello" } }"#);
        let Props::Component(map) = &n.props else {
            panic!("expected component map, got {:?}", n.props);
        };
        assert_eq!(map.get("text"), Some(&IrValue::Str("hello".into())));

        let n: Node = json(
            r#"{ "id": "b", "type": "my_comp", "props": { "label": "Continue", "count": 2 } }"#,
        );
        assert!(matches!(&n.props, Props::Component(map) if map.len() == 2));

        // Absent props parse as the empty-map sentinel, for both kinds.
        let n: Node = json(r#"{ "id": "n", "type": "button" }"#);
        assert_eq!(n.props, Props::default());
        let n: Node = json(r#"{ "id": "n", "type": "my_comp" }"#);
        assert_eq!(n.props, Props::default());
    }

    #[test]
    fn node_props_reject_mismatched_shapes() {
        // Key mismatch: tagged text props on a button node.
        let err = serde_json::from_str::<Node>(
            r#"{ "id": "save", "type": "button", "props": { "text": { "content": "hi" } } }"#,
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("save") && err.contains("button"), "got: {err}");

        // Multi-key object on a primitive node.
        let err = serde_json::from_str::<Node>(
            r#"{ "id": "save", "type": "button", "props": { "button": {}, "label": "x" } }"#,
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("save") && err.contains("button"), "got: {err}");

        // Inner parse failure (missing required `content`) names id + type.
        let err = serde_json::from_str::<Node>(
            r#"{ "id": "title", "type": "text", "props": { "text": { "size": "$text.lg" } } }"#,
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("title") && err.contains("text"), "got: {err}");

        // Non-object props on a primitive node.
        assert!(
            serde_json::from_str::<Node>(r#"{ "id": "save", "type": "button", "props": "hello" }"#)
                .is_err()
        );
        // `props: null` stays an error, not absent.
        assert!(
            serde_json::from_str::<Node>(r#"{ "id": "save", "type": "button", "props": null }"#)
                .is_err()
        );
    }

    #[test]
    fn node_props_round_trip_is_identity() {
        let sources = [
            r#"{ "id": "n", "type": "page", "props": { "page": { "layout": "row" } } }"#,
            r#"{ "id": "n", "type": "container", "props": { "container": { "gap": "$space.2" } } }"#,
            r#"{ "id": "n", "type": "text", "props": { "text": { "content": "Hello" } } }"#,
            r#"{ "id": "n", "type": "image", "props": { "image": { "src": "logo.png", "fit": "cover" } } }"#,
            r#"{ "id": "n", "type": "overlay", "props": { "overlay": { "dismissible": false } } }"#,
            r#"{ "id": "n", "type": "button", "props": { "button": { "label": "Save", "variant": "primary" } } }"#,
            r#"{ "id": "n", "type": "text_input", "props": { "text_input": { "placeholder": "Email" } } }"#,
            r#"{ "id": "n", "type": "select", "props": { "select": { "placeholder": "Pick one" } } }"#,
            r#"{ "id": "n", "type": "checkbox", "props": { "checkbox": { "label": "Accept" } } }"#,
            r#"{ "id": "n", "type": "radio", "props": { "radio": { "group": "plan", "value": "pro" } } }"#,
            r#"{ "id": "n", "type": "switch", "props": { "switch": { "label": "Notify" } } }"#,
            r#"{ "id": "n", "type": "slider", "props": { "slider": { "min": 0, "max": 100, "step": 1 } } }"#,
            // Grid child placement, null element and omitted form included.
            r#"{ "id": "n", "type": "container", "props": { "container": { "span": [2, 1] } } }"#,
            r#"{ "id": "n", "type": "container", "props": { "container": { "span": [null, 2] } } }"#,
            r#"{ "id": "n", "type": "text", "props": { "text": { "content": "x", "span": [1] } } }"#,
            // Component maps, including a single-key primitive-name key.
            r#"{ "id": "n", "type": "my_comp", "props": { "text": "hello" } }"#,
            r#"{ "id": "n", "type": "my_comp", "props": { "label": "Continue", "count": 2 } }"#,
            // Absent props.
            r#"{ "id": "n", "type": "button" }"#,
            r#"{ "id": "n", "type": "my_comp" }"#,
        ];
        for source in sources {
            let n: Node = json(source);
            let text = serde_json::to_string(&n).unwrap();
            let back: Node = serde_json::from_str(&text).unwrap();
            assert_eq!(n, back, "{source} changed across round-trip");
        }
    }

    #[test]
    fn envelope_blocks_reject_unknown_keys() {
        // a11y.
        assert!(
            serde_json::from_str::<Node>(
                r#"{ "id": "n", "type": "button", "a11y": { "label": "Save", "bogus": 1 } }"#
            )
            .is_err()
        );
        // select options: mixed shapes are errors, not dropped keys.
        assert!(
            serde_json::from_str::<Node>(
                r#"{ "id": "n", "type": "select",
                     "options": { "items": [ { "value": "br", "label": "Brazil" } ], "over": "@data.x" } }"#
            )
            .is_err()
        );
        assert!(
            serde_json::from_str::<Node>(
                r#"{ "id": "n", "type": "select",
                     "options": { "items": [ { "value": "br", "label": "Brazil", "bogus": 1 } ] } }"#
            )
            .is_err()
        );
        // State layer: with Style closed, `{"nodes": ...}` no longer parses
        // as sugar (it is not the full form either: `style` is required).
        assert!(serde_json::from_str::<StateLayer>(r#"{ "nodes": { "dot": {} } }"#).is_err());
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
