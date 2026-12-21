//! Wave 11: component instance expansion — the pure evaluation half.
//!
//! Pure companion of [`super::eval`] and [`super::eval_nodes`]: same
//! ownership (read-only, no state mutation, no Rhai execution, no GPUI),
//! same diagnostic/fallback policy. The planner ([`super::frame_plan`])
//! consumes [`EvalContext::expand_instance`] when it meets a node whose
//! `type` is not a primitive: the instance renders as its component
//! subtree instead of an identified placeholder.
//!
//! # Expansion semantics (docs/ir-components.md)
//!
//! - **Instance = component root**: the instance's `id` replaces the
//!   root's `id: "self"`; its `class`, `style`, `states` and `bindings`
//!   merge onto the component root (classes append after the root's own —
//!   later classes win per key in the cascade; style/states/bindings merge
//!   per key, the instance winning conflicts); the instance's inline
//!   `children` append after the component root's own children.
//! - **Instance placement geometry**: instance props that are not
//!   declared in `props_schema` but are placement geometry of the root
//!   primitive (`is_geometry_prop` + accepted by the root contract) apply
//!   to the component root's typed props instead of filling holes.
//! - **`@props.x` holes** inside the body resolve against the instance
//!   props. Prop values may themselves be `@...` refs — they resolve in
//!   the **instance's** scope (enclosing repeat aliases, frame state,
//!   inline data, and — for nested instances — the enclosing expansion's
//!   props), before the expansion scope is entered.
//! - **Resolution order** is the caller's concern
//!   ([`EvalContext::find_component`]: frame-local > project registries);
//!   an unknown name never reaches this module.
//! - **Cycle detection**: the expansion chain rides in [`EvalScope`]
//!   (outermost first). An instance whose component name is already on
//!   the chain is refused with a [`DiagnosticKind::ComponentCycle`]
//!   diagnostic — never a hang, never a panic. This is defense in depth:
//!   the load-time validator already rejects root-chain cycles
//!   (`Scope::contract`, `src/validate.rs`).
//!
//! # Fallback policy
//!
//! A prop value that fails to resolve records its diagnostic and stays
//! absent from the expansion scope (the existing eval policy: the value
//! is absent, never guessed) — the expansion itself still proceeds, and
//! any `@props.x` hole that needed it reports the missing prop. A
//! placement-geometry prop whose resolved value does not read as the
//! root's typed prop records [`DiagnosticKind::TypeMismatch`] and is
//! skipped, keeping the component root's own value. Only a component
//! cycle refuses the expansion (`None`).

use super::diagnostics::{DiagnosticKind, RenderDiagnostic, RenderDiagnostics};
use super::eval::{EvalContext, EvalScope};
use crate::primitives::{PrimitiveProps, Props, accepted_props, is_geometry_prop};
use crate::style::Style;
use crate::{Component, IrValue, Node, NodeType};
use std::collections::BTreeMap;

/// One expanded component instance: the merged component root node and
/// the scope its subtree plans in.
#[derive(Debug, Clone, PartialEq)]
pub struct InstanceExpansion {
    /// The component root with the instance merged onto it (see the
    /// module docs): instance id, merged class/style/states/bindings,
    /// placement geometry applied to the root props, instance children
    /// appended.
    pub root: Node,
    /// The expansion scope: the instance's enclosing scope plus the
    /// resolved instance props (`@props.x` holes) and the expansion chain
    /// link (cycle detection).
    pub scope: EvalScope,
}

impl<'a> EvalContext<'a> {
    /// Expand one component instance node into its component subtree root.
    ///
    /// `node` is the instance node, `component` its resolved definition
    /// (the caller resolves the name through [`EvalContext::find_component`]),
    /// `scope` the instance's enclosing scope and `node_path` its stable
    /// path (the expanded root plans at the same path — the instance id
    /// replaces `self`).
    ///
    /// Returns `None` only when the expansion is refused: a component
    /// cycle (the kind is already on the scope's expansion chain), with
    /// the [`DiagnosticKind::ComponentCycle`] diagnostic recorded. Every
    /// other failure keeps the expansion total per the module's fallback
    /// policy.
    pub fn expand_instance(
        &self,
        node: &Node,
        component: &Component,
        scope: &EvalScope,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) -> Option<InstanceExpansion> {
        // Cycle detection: the chain rides in the scope, so it survives
        // every planner recursion (boxes, repeats) without extra state.
        if scope
            .expansion_chain()
            .iter()
            .any(|name| name == &node.kind)
        {
            let mut chain: Vec<&str> = scope.expansion_chain().iter().map(String::as_str).collect();
            chain.push(&node.kind);
            diags.push(RenderDiagnostic::new(
                node_path,
                Some(node.kind.clone()),
                DiagnosticKind::ComponentCycle,
                format!(
                    "component cycle: `{}` is already being expanded ({})",
                    node.kind,
                    chain.join(" -> ")
                ),
            ));
            return None;
        }

        // Resolve the instance props in the INSTANCE's scope: values may
        // be literals or `@...` refs into the enclosing scopes (repeat
        // aliases, frame state, inline data, an enclosing expansion's
        // props). `$...` token refs pass through for the presentation
        // layer. A value that fails to resolve stays absent (diagnostic
        // recorded by `eval_ir_value`).
        let contract = self.root_contract(component);
        let mut props: BTreeMap<String, IrValue> = BTreeMap::new();
        let mut geometry: Vec<(String, IrValue)> = Vec::new();
        if let Some(map) = node.props.as_component_map() {
            for (name, value) in map {
                let Some(resolved) = self.eval_ir_value(scope, value, node_path, diags) else {
                    continue;
                };
                // props_schema membership wins over geometry (the same
                // precedence the validator applies in `check_instance`).
                let placement_geometry = !component.props_schema.contains_key(name)
                    && contract.is_some_and(|c| {
                        is_geometry_prop(name) && accepted_props(c).contains(&name.as_str())
                    });
                if placement_geometry {
                    geometry.push((name.clone(), resolved));
                } else {
                    props.insert(name.clone(), resolved);
                }
            }
        }

        // Merge the instance onto the component root (docs/ir-components.md
        // "Instance = component root").
        let mut root = component.root.clone();
        root.id = node.id.clone();
        // Classes append after the root's own: the cascade applies them in
        // order, so the instance's classes win per key.
        root.class.extend(node.class.iter().cloned());
        root.style = merge_style(&root.style, &node.style);
        for (name, layer) in &node.states {
            root.states.insert(name.clone(), layer.clone());
        }
        for (name, reference) in &node.bindings {
            root.bindings.insert(name.clone(), reference.clone());
        }
        // Instance children append after the component root's own children.
        root.children.extend(node.children.iter().cloned());
        if !geometry.is_empty() {
            root.props = merge_geometry_props(
                &root.props,
                &component.root.kind,
                &geometry,
                node_path,
                diags,
            );
        }

        Some(InstanceExpansion {
            root,
            scope: scope.enter_expansion(&node.kind, props),
        })
    }

    /// The primitive contract at the root of a (possibly nested) component
    /// chain, mirroring the validator's `Scope::contract` resolution
    /// (frame-local > project registries). `None` when the chain does not
    /// terminate on a primitive (unknown name or root-chain cycle) —
    /// placement-geometry classification then falls back to schema-only.
    fn root_contract(&self, component: &Component) -> Option<NodeType> {
        let mut seen: Vec<&str> = Vec::new();
        let mut kind: &str = &component.root.kind;
        loop {
            if let Ok(primitive) = NodeType::try_from(kind) {
                return Some(primitive);
            }
            if seen.contains(&kind) {
                return None;
            }
            seen.push(kind);
            kind = &self.find_component(kind)?.root.kind;
        }
    }
}

/// Per-key style merge: the instance's style overrides the component
/// root's style key by key (docs/ir-components.md "Instance = component
/// root" — the instance's fields merge onto the root). Keys the instance
/// does not set keep the root's value.
fn merge_style(base: &Style, over: &Style) -> Style {
    macro_rules! key {
        ($field:ident) => {
            over.$field.clone().or_else(|| base.$field.clone())
        };
    }
    Style {
        align: key!(align),
        background: key!(background),
        border: key!(border),
        border_color: key!(border_color),
        color: key!(color),
        justify: key!(justify),
        line_height: key!(line_height),
        opacity: key!(opacity),
        radius: key!(radius),
        scrollbar: key!(scrollbar),
        shadow: key!(shadow),
        typography: key!(typography),
    }
}

/// Overlay resolved placement-geometry props onto the component root's
/// props (docs/ir-components.md "Instance placement geometry").
///
/// Works through the JSON form so the typed root props keep their
/// type-directed parsing: a primitive root's props serialize to their
/// tagged object (`{"container": {...}}`; the absent-props sentinel
/// becomes `{"<kind>": {}}`) and each geometry prop overlays one inner
/// key; a component-typed root (a nested instance) carries a props map,
/// and the geometry props pass through it so the recursive expansion
/// classifies them against the inner component. Each prop parses back
/// independently: a value that does not read as the root's typed prop
/// records [`DiagnosticKind::TypeMismatch`] and is skipped, keeping the
/// root's own value — never a panic, never a silent drop.
fn merge_geometry_props(
    root_props: &Props,
    root_kind: &str,
    geometry: &[(String, IrValue)],
    node_path: &str,
    diags: &mut RenderDiagnostics,
) -> Props {
    let primitive_root = NodeType::try_from(root_kind).is_ok();
    let serialized = match serde_json::to_value(root_props) {
        Ok(value) => value,
        Err(err) => {
            // Defensive: serialization of these structs is infallible for
            // JSON-representable values; keep the root's props on failure.
            diags.push(RenderDiagnostic::new(
                node_path,
                None,
                DiagnosticKind::InvalidComposite,
                format!("component root props do not serialize: {err}; keeping them unchanged"),
            ));
            return root_props.clone();
        }
    };
    let mut merged = if primitive_root {
        match &serialized {
            serde_json::Value::Object(map) if map.len() == 1 && map.contains_key(root_kind) => {
                serialized.clone()
            }
            // The absent-props sentinel (an empty component map on a
            // primitive root): rebuild the tagged shape.
            serde_json::Value::Object(map) if map.is_empty() => {
                let mut tagged = serde_json::Map::new();
                tagged.insert(
                    root_kind.to_string(),
                    serde_json::Value::Object(serde_json::Map::new()),
                );
                serde_json::Value::Object(tagged)
            }
            // Invalid IR (a primitive root carrying a component props
            // map): leave the props untouched — the planner diagnoses the
            // mismatched props at the root.
            _ => {
                diags.push(RenderDiagnostic::new(
                    node_path,
                    Some(root_kind.to_string()),
                    DiagnosticKind::InvalidComposite,
                    format!(
                        "component root `{root_kind}` carries mismatched props; placement geometry is not merged"
                    ),
                ));
                return root_props.clone();
            }
        }
    } else {
        serialized.clone()
    };

    for (name, resolved) in geometry {
        let Ok(json) = serde_json::to_value(resolved) else {
            continue;
        };
        let mut candidate = merged.clone();
        let overlaid = match &mut candidate {
            serde_json::Value::Object(map) if primitive_root => match map.get_mut(root_kind) {
                Some(serde_json::Value::Object(inner)) => {
                    inner.insert(name.clone(), json);
                    true
                }
                _ => false,
            },
            serde_json::Value::Object(map) => {
                map.insert(name.clone(), json);
                true
            }
            _ => false,
        };
        if !overlaid {
            continue;
        }
        // Parse back through the same type-directed dispatch the loader
        // uses (tagged primitive props vs a component props map) — not
        // the content heuristic, which a single-key map could fool.
        let parsed = if primitive_root {
            serde_json::from_value::<PrimitiveProps>(candidate.clone()).map(Props::Primitive)
        } else {
            serde_json::from_value::<BTreeMap<String, IrValue>>(candidate.clone())
                .map(Props::Component)
        };
        match parsed {
            Ok(_) => merged = candidate,
            Err(err) => {
                diags.push(RenderDiagnostic::new(
                    node_path,
                    Some(name.clone()),
                    DiagnosticKind::TypeMismatch,
                    format!(
                        "instance placement prop `{name}` does not read as the root `{root_kind}` prop: {err}; keeping the component root's own value"
                    ),
                ));
            }
        }
    }

    // Every accepted step parsed cleanly, so the final parse succeeds;
    // the fallback keeps the function total regardless.
    let parsed = if primitive_root {
        serde_json::from_value::<PrimitiveProps>(merged.clone()).map(Props::Primitive)
    } else {
        serde_json::from_value::<BTreeMap<String, IrValue>>(merged.clone()).map(Props::Component)
    };
    parsed.unwrap_or_else(|_| root_props.clone())
}

#[cfg(test)]
mod tests {
    use super::super::eval::support::*;
    use super::*;
    use crate::primitives::{PrimitiveProps, Sizing};

    /// Parse a component definition from its JSON form.
    fn component(json: &str) -> Component {
        serde_json::from_str(json).unwrap()
    }

    /// A `card` component: container root `self` with one text child
    /// holding a `@props.title` hole.
    const CARD: &str = r#"{
        "props_schema": { "title": "string" },
        "root": { "id": "self", "type": "container",
            "props": { "container": { "layout": "column", "gap": "$space.1" } },
            "class": ["card"],
            "children": [
                { "id": "title", "type": "text",
                  "props": { "text": { "content": "@props.title" } } }
            ] }
    }"#;

    fn card_instance(props: &str) -> Node {
        parse_node(&format!(
            r#"{{ "id": "my-card", "type": "card", "props": {props} }}"#
        ))
    }

    #[test]
    fn expansion_replaces_the_root_id_and_enters_the_expansion_scope() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let component = component(CARD);
        let node = card_instance(r#"{ "title": "Hello" }"#);
        let mut diags = RenderDiagnostics::new();
        let expansion = ctx
            .expand_instance(
                &node,
                &component,
                &EvalScope::new(),
                "root/my-card",
                &mut diags,
            )
            .expect("expansion succeeds");
        // The instance id replaces `self`; the root kind/props are the
        // component's own.
        assert_eq!(expansion.root.id, "my-card");
        assert_eq!(expansion.root.kind, "container");
        assert_eq!(expansion.root.class, vec!["card".to_string()]);
        assert_eq!(expansion.root.children.len(), 1);
        assert_eq!(expansion.root.children[0].id, "title");
        // The expansion scope carries the resolved props and the chain.
        assert!(expansion.scope.has_props());
        assert_eq!(expansion.scope.expansion_chain(), &["card".to_string()]);
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn props_resolve_literals_and_refs_in_the_instance_scope() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let component = component(CARD);
        let mut diags = RenderDiagnostics::new();

        // Literal prop value.
        let node = card_instance(r#"{ "title": "Literal" }"#);
        let expansion = ctx
            .expand_instance(
                &node,
                &component,
                &EvalScope::new(),
                "root/my-card",
                &mut diags,
            )
            .unwrap();
        let mut probe = RenderDiagnostics::new();
        assert_eq!(
            ctx.eval_reference(
                &expansion.scope,
                "@props.title",
                "root/my-card/title",
                &mut probe
            ),
            Some(IrValue::Str("Literal".into()))
        );

        // `@ref` prop value: a frame state ref resolves in the instance's
        // scope (constructed frame: form.email = ada@example.com).
        let node = card_instance(r#"{ "title": "@form.email" }"#);
        let expansion = ctx
            .expand_instance(
                &node,
                &component,
                &EvalScope::new(),
                "root/my-card",
                &mut diags,
            )
            .unwrap();
        assert_eq!(
            ctx.eval_reference(
                &expansion.scope,
                "@props.title",
                "root/my-card/title",
                &mut probe
            ),
            Some(IrValue::Str("ada@example.com".into()))
        );

        // `@ref` into an enclosing repeat alias scope.
        let node = card_instance(r#"{ "title": "@row.name" }"#);
        let mut scope = EvalScope::new();
        scope.push_alias("row", ir(r#"{ "name": "Ada" }"#));
        let expansion = ctx
            .expand_instance(
                &node,
                &component,
                &scope,
                "root/list/row[int:1]/my-card",
                &mut diags,
            )
            .unwrap();
        assert_eq!(
            ctx.eval_reference(
                &expansion.scope,
                "@props.title",
                "root/my-card/title",
                &mut probe
            ),
            Some(IrValue::Str("Ada".into()))
        );

        // `$token` prop values pass through untouched for presentation.
        let node = card_instance(r#"{ "title": "$color.primary" }"#);
        let expansion = ctx
            .expand_instance(
                &node,
                &component,
                &EvalScope::new(),
                "root/my-card",
                &mut diags,
            )
            .unwrap();
        assert_eq!(
            ctx.eval_reference(
                &expansion.scope,
                "@props.title",
                "root/my-card/title",
                &mut probe
            ),
            Some(IrValue::Str("$color.primary".into()))
        );
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn unresolvable_prop_values_stay_absent_with_a_diagnostic() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let component = component(CARD);
        let node = card_instance(r#"{ "title": "@data.missing" }"#);
        let mut diags = RenderDiagnostics::new();
        // The expansion still proceeds; the prop is absent and the hole
        // reports it when read.
        let expansion = ctx
            .expand_instance(
                &node,
                &component,
                &EvalScope::new(),
                "root/my-card",
                &mut diags,
            )
            .expect("expansion proceeds without the prop");
        assert!(!diags.is_empty());
        assert_eq!(diags.items()[0].kind(), DiagnosticKind::UnresolvedReference);
        let mut probe = RenderDiagnostics::new();
        assert!(
            ctx.eval_reference(
                &expansion.scope,
                "@props.title",
                "root/my-card/title",
                &mut probe
            )
            .is_none()
        );
        assert_eq!(probe.items()[0].kind(), DiagnosticKind::UnresolvedReference);
    }

    #[test]
    fn instance_class_style_states_and_bindings_merge_onto_the_root() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let component = component(
            r##"{
                "props_schema": { "title": "string" },
                "root": { "id": "self", "type": "container",
                    "class": ["base"],
                    "style": { "color": "#111111", "radius": "2px" },
                    "states": { "hover": { "background": "$color.surface-hover" } },
                    "bindings": { "value": "@form.email", "disabled": "@ui.open" },
                    "children": [] }
            }"##,
        );
        let node = parse_node(
            r##"{ "id": "my-card", "type": "card",
                 "props": { "title": "Hi" },
                 "class": ["extra"],
                 "style": { "color": "#222222", "opacity": 0.5 },
                 "states": { "pressed": { "background": "$color.surface-pressed" } },
                 "bindings": { "disabled": "@ui.count" } }"##,
        );
        let mut diags = RenderDiagnostics::new();
        let expansion = ctx
            .expand_instance(
                &node,
                &component,
                &EvalScope::new(),
                "root/my-card",
                &mut diags,
            )
            .unwrap();
        let root = &expansion.root;
        // Classes append: the root's own first, the instance's after.
        assert_eq!(root.class, vec!["base".to_string(), "extra".to_string()]);
        // Style merges per key, the instance winning conflicts.
        assert_eq!(root.style.color, Some(IrValue::Str("#222222".into())));
        assert_eq!(root.style.radius, Some(IrValue::Str("2px".into())));
        assert_eq!(root.style.opacity, Some(IrValue::Float(0.5)));
        // States and bindings merge per key, the instance winning.
        assert_eq!(root.states.len(), 2);
        assert!(root.states.contains_key("hover") && root.states.contains_key("pressed"));
        assert_eq!(
            root.bindings.get("value").map(String::as_str),
            Some("@form.email")
        );
        assert_eq!(
            root.bindings.get("disabled").map(String::as_str),
            Some("@ui.count")
        );
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn instance_children_append_after_the_component_roots_own() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let component = component(CARD);
        let node = parse_node(
            r#"{ "id": "my-card", "type": "card",
                 "props": { "title": "Hi" },
                 "children": [
                     { "id": "extra-a", "type": "container" },
                     { "id": "extra-b", "type": "text",
                       "props": { "text": { "content": "B" } } }
                 ] }"#,
        );
        let mut diags = RenderDiagnostics::new();
        let expansion = ctx
            .expand_instance(
                &node,
                &component,
                &EvalScope::new(),
                "root/my-card",
                &mut diags,
            )
            .unwrap();
        let ids: Vec<&str> = expansion
            .root
            .children
            .iter()
            .map(|child| child.id.as_str())
            .collect();
        assert_eq!(ids, ["title", "extra-a", "extra-b"]);
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn placement_geometry_props_apply_to_the_root_typed_props() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let component = component(CARD);
        // `width`/`gap` are placement geometry of the container root;
        // `title` is a schema prop and stays a hole fill.
        let node =
            card_instance(r#"{ "title": "Hi", "width": { "mode": "fill" }, "gap": "$space.2" }"#);
        let mut diags = RenderDiagnostics::new();
        let expansion = ctx
            .expand_instance(
                &node,
                &component,
                &EvalScope::new(),
                "root/my-card",
                &mut diags,
            )
            .unwrap();
        let Props::Primitive(PrimitiveProps::Container(container)) = &expansion.root.props else {
            panic!(
                "expected typed container props, got {:?}",
                expansion.root.props
            );
        };
        assert_eq!(
            container.width,
            Some(crate::Prop::Value(crate::primitives::Size::Sizing(
                Sizing::Fill
            )))
        );
        // The root's own `gap` ($space.1) is overridden by the instance's.
        assert_eq!(
            container.gap,
            Some(crate::Prop::Value(crate::primitives::Token(
                "$space.2".into()
            )))
        );
        // The root's own layout prop survives the merge.
        assert!(container.layout.is_some());
        // `title` is not geometry: it fills the hole in the scope.
        let mut probe = RenderDiagnostics::new();
        assert_eq!(
            ctx.eval_reference(
                &expansion.scope,
                "@props.title",
                "root/my-card/title",
                &mut probe
            ),
            Some(IrValue::Str("Hi".into()))
        );
        assert!(
            ctx.eval_reference(&expansion.scope, "@props.width", "root/my-card", &mut probe)
                .is_none(),
            "geometry props are not hole fills"
        );
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn geometry_props_merge_onto_the_absent_props_sentinel() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        // A root with no props at all parses as the empty-map sentinel.
        let component = component(
            r#"{ "props_schema": { "title": "string" },
                 "root": { "id": "self", "type": "container" } }"#,
        );
        let node =
            card_instance(r#"{ "title": "Hi", "width": { "mode": "fixed", "value": 120 } }"#);
        let mut diags = RenderDiagnostics::new();
        let expansion = ctx
            .expand_instance(
                &node,
                &component,
                &EvalScope::new(),
                "root/my-card",
                &mut diags,
            )
            .unwrap();
        let Props::Primitive(PrimitiveProps::Container(container)) = &expansion.root.props else {
            panic!(
                "expected typed container props, got {:?}",
                expansion.root.props
            );
        };
        assert_eq!(
            container.width,
            Some(crate::Prop::Value(crate::primitives::Size::Sizing(
                Sizing::Fixed {
                    value: crate::primitives::Number::Int(120)
                }
            )))
        );
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn malformed_geometry_values_are_diagnosed_and_skipped() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let component = component(CARD);
        // `"not-a-size"` does not read as the root's `width` prop.
        let node = card_instance(r#"{ "title": "Hi", "width": "not-a-size" }"#);
        let mut diags = RenderDiagnostics::new();
        let expansion = ctx
            .expand_instance(
                &node,
                &component,
                &EvalScope::new(),
                "root/my-card",
                &mut diags,
            )
            .unwrap();
        // The root keeps its own props (no width overlays).
        let Props::Primitive(PrimitiveProps::Container(container)) = &expansion.root.props else {
            panic!("expected typed container props");
        };
        assert_eq!(container.width, None);
        let findings = diags.of_kind(DiagnosticKind::TypeMismatch);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].reference(), Some("width"));
    }

    #[test]
    fn component_cycles_are_refused_with_a_diagnostic() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let component = component(CARD);
        let node = card_instance(r#"{ "title": "Hi" }"#);

        // Direct cycle: the chain already holds `card`.
        let scope = EvalScope::new().enter_expansion("card", BTreeMap::new());
        let mut diags = RenderDiagnostics::new();
        assert!(
            ctx.expand_instance(&node, &component, &scope, "root/my-card", &mut diags)
                .is_none()
        );
        let findings = diags.of_kind(DiagnosticKind::ComponentCycle);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].node_path(), "root/my-card");
        assert_eq!(findings[0].reference(), Some("card"));
        assert!(findings[0].message().contains("card -> card"));

        // Transitive cycle: `card` is on the chain through another component.
        let scope = EvalScope::new()
            .enter_expansion("outer", BTreeMap::new())
            .enter_expansion("card", BTreeMap::new());
        let mut diags = RenderDiagnostics::new();
        assert!(
            ctx.expand_instance(&node, &component, &scope, "root/x", &mut diags)
                .is_none()
        );
        assert!(
            diags.of_kind(DiagnosticKind::ComponentCycle)[0]
                .message()
                .contains("outer -> card -> card")
        );

        // A different component on the chain is NOT a cycle.
        let scope = EvalScope::new().enter_expansion("other", BTreeMap::new());
        let mut diags = RenderDiagnostics::new();
        assert!(
            ctx.expand_instance(&node, &component, &scope, "root/y", &mut diags)
                .is_some()
        );
        assert!(diags.is_empty());
    }

    #[test]
    fn nested_expansions_replace_props_and_grow_the_chain() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let outer_component = component(CARD);
        // The inner instance kind is `chip` (a different name — nesting the
        // SAME name would be a cycle, correctly refused); the definition
        // shape is shared for the test.
        let inner_component = component(CARD);
        let mut diags = RenderDiagnostics::new();

        // Outer expansion of `card`: props { title: "outer" }.
        let outer_node = card_instance(r#"{ "title": "outer" }"#);
        let outer = ctx
            .expand_instance(
                &outer_node,
                &outer_component,
                &EvalScope::new(),
                "root/outer",
                &mut diags,
            )
            .unwrap();

        // Inner instance of `chip` inside the outer body passes the outer
        // hole through: its prop value `@props.title` resolves in the OUTER
        // expansion scope before the inner scope is entered.
        let inner_node = parse_node(
            r#"{ "id": "inner", "type": "chip", "props": { "title": "@props.title" } }"#,
        );
        let inner = ctx
            .expand_instance(
                &inner_node,
                &inner_component,
                &outer.scope,
                "root/outer/inner",
                &mut diags,
            )
            .unwrap();
        let mut probe = RenderDiagnostics::new();
        assert_eq!(
            ctx.eval_reference(
                &inner.scope,
                "@props.title",
                "root/outer/inner/title",
                &mut probe
            ),
            Some(IrValue::Str("outer".into())),
            "the pass-through hole resolves against the outer instance"
        );
        assert_eq!(
            inner.scope.expansion_chain(),
            &["card".to_string(), "chip".to_string()]
        );
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }

    #[test]
    fn root_contract_follows_nested_component_roots() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let mut frame = constructed_frame();
        // `wrapper`'s root is an instance of `card` (a component-typed
        // root): the transitive contract is card's container root.
        frame.components.insert("card".into(), component(CARD));
        frame.components.insert(
            "wrapper".into(),
            component(
                r#"{ "props_schema": { "title": "string" },
                     "root": { "id": "self", "type": "card",
                               "props": { "title": "@props.title" } } }"#,
            ),
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let wrapper = frame.components.get("wrapper").unwrap();
        assert_eq!(ctx.root_contract(wrapper), Some(NodeType::Container));

        // A root-chain cycle does not terminate: None.
        frame.components.insert(
            "loopy".into(),
            component(
                r#"{ "props_schema": {},
                     "root": { "id": "self", "type": "loopy" } }"#,
            ),
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let loopy = frame.components.get("loopy").unwrap();
        assert_eq!(ctx.root_contract(loopy), None);
    }

    #[test]
    fn geometry_props_pass_through_component_typed_roots() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let mut frame = constructed_frame();
        frame.components.insert("card".into(), component(CARD));
        frame.components.insert(
            "wrapper".into(),
            component(
                r#"{ "props_schema": { "title": "string" },
                     "root": { "id": "self", "type": "card",
                               "props": { "title": "@props.title" } } }"#,
            ),
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let wrapper = frame.components.get("wrapper").unwrap().clone();
        // `width` is geometry of the transitive container root: it passes
        // through the wrapper root's props map for the recursive expansion.
        let node = parse_node(
            r#"{ "id": "w", "type": "wrapper",
                 "props": { "title": "Hi", "width": { "mode": "fill" } } }"#,
        );
        let mut diags = RenderDiagnostics::new();
        let expansion = ctx
            .expand_instance(&node, &wrapper, &EvalScope::new(), "root/w", &mut diags)
            .unwrap();
        let Some(map) = expansion.root.props.as_component_map() else {
            panic!(
                "expected a component props map, got {:?}",
                expansion.root.props
            );
        };
        assert_eq!(map.get("width"), Some(&ir(r#"{ "mode": "fill" }"#)));
        // `title` is a schema prop of wrapper: it stays a hole fill.
        let mut probe = RenderDiagnostics::new();
        assert_eq!(
            ctx.eval_reference(&expansion.scope, "@props.title", "root/w", &mut probe),
            Some(IrValue::Str("Hi".into()))
        );
        assert!(diags.is_empty(), "diags: {:?}", diags.items());
    }
}
