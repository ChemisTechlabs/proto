//! Wave 8: node-level static evaluation — repeat expansion, visibility and
//! initial control presentation inputs.
//!
//! Pure companion of [`super::eval`]: same ownership (read-only, no state
//! mutation, no Rhai execution, no GPUI), same diagnostic/fallback policy.
//!
//! - [`EvalContext::expand_repeat`] evaluates `repeat.over` in the
//!   enclosing scope and binds `repeat.as` to each item record, producing
//!   items with **stable domain keys** from `repeat.key` — never list
//!   indices. Nested repeats (`@i.children`) resolve through the outer
//!   alias scopes.
//! - [`EvalContext::eval_visibility`] evaluates `visible` as a strict
//!   boolean. `visible: "fn:..."` yields an identified
//!   [`Visibility::FnPlaceholder`] plus a render warning, so Wave 9 can
//!   render an identified placeholder instead of crashing. Unresolved or
//!   non-boolean `@` visibility falls back to **visible with a warning**
//!   (render with an unresolved indicator; truthiness is never guessed
//!   silently). That fallback is defense in depth for unvalidated input
//!   and dynamically unknown values only: for validated IR the validator
//!   (`src/validate.rs`) already rejects non-boolean direct state refs and
//!   `@props.x` declarations as `TypeMismatch` Errors, and statically
//!   checks alias/`@data` refs into inline data.
//! - [`EvalContext::initial_control_state`] reads the initial
//!   `disabled`/`checked`/`value` presentation inputs from bindings and
//!   prop defaults. Read-only: no runtime interaction and no two-way
//!   writes.
//!
//! Frame states and breakpoints remain Wave 11 work; component instance
//! expansion (Wave 11) lives in [`super::eval_components`]; `image`
//! paints since issue #36 (planned in [`super::frame_plan::plan_image`],
//! which resolves and decodes the asset) and `overlay` paints since the overlay
//! step (static placement-level layer) — `button` paints since the
//! primitive-defaults step, `text_input` / `select` since the
//! leaf-controls step, and `checkbox` / `radio` / `switch` / `slider`
//! since the composite-controls step: their disabled opacity, alt chrome,
//! initial content and checked/value positions read the
//! [`InitialControlState`] resolved here (select options resolve in the
//! planner, [`super::frame_plan`]).

use super::diagnostics::{DiagnosticKind, RenderDiagnostic, RenderDiagnostics};
use super::eval::{EvalContext, EvalScope, RepeatItem};
use crate::primitives::{PrimitiveProps, Props};
use crate::values::FnRef;
use crate::{IrValue, Node, Prop};

/// Initial presentation inputs of one control node, read-only.
///
/// `disabled` comes from a `disabled` binding or the primitive's `disabled`
/// prop; `checked` and `value` come from their two-way bindings, resolved
/// against the initial binding context. Nothing here writes state; runtime
/// interaction is out of scope for this wave.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct InitialControlState {
    disabled: Option<bool>,
    checked: Option<bool>,
    value: Option<IrValue>,
}

impl InitialControlState {
    /// Start-disabled flag, when resolvable.
    pub fn disabled(&self) -> Option<bool> {
        self.disabled
    }

    /// Initial checked state from the `checked` binding, when resolvable.
    pub fn checked(&self) -> Option<bool> {
        self.checked
    }

    /// Initial bound value from the `value` binding, when resolvable.
    pub fn value(&self) -> Option<&IrValue> {
        self.value.as_ref()
    }
}

/// Visibility of one node after static evaluation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Visibility {
    /// Render the node.
    Visible,
    /// Do not render the node (strict `false`).
    Hidden,
    /// `visible: "fn:..."`: Rhai is not executed by the static foundation.
    /// Wave 9 renders an identified placeholder for the node instead.
    FnPlaceholder {
        /// The referenced function name (without the `fn:` prefix).
        function: String,
    },
}

impl<'a> EvalContext<'a> {
    // ------------------------------------------------------------------
    // Repeat expansion
    // ------------------------------------------------------------------

    /// Expand `node.repeat` into stable items.
    ///
    /// `repeat.over` is evaluated in the **enclosing** scope (docs/
    /// ir-data-events.md §1) and must resolve to a list; each item record
    /// must carry the `repeat.key` field as a scalar, which becomes the
    /// stable domain key. The alias `repeat.as` is bound to the item record
    /// in the item's scope, so nested refs (`@row.label`, `@i.children`)
    /// and nested repeats resolve.
    ///
    /// **Caller contract for Wave 9**: check `node.repeat.is_some()` before
    /// calling this. A node without `repeat` yields an empty vec meaning
    /// "render the node once as-is" — never "render nothing".
    ///
    /// Key policy: items with a missing or non-scalar key are skipped with
    /// a diagnostic — there is no index fallback. **Duplicate domain keys**
    /// are detected by their typed encoding
    /// ([`super::diagnostics::encode_repeat_key`]): the first occurrence
    /// wins, every later duplicate is skipped with a
    /// [`DiagnosticKind::DuplicateRepeatKey`] diagnostic, so stable paths
    /// and future ElementIds stay unique. Keys of different scalar types
    /// (`Int(1)` vs `Str("1")`) are distinct and both kept.
    ///
    /// Returns `None` when the source cannot be evaluated or is not a list
    /// (diagnostics recorded).
    pub fn expand_repeat(
        &self,
        node: &Node,
        scope: &EvalScope,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) -> Option<Vec<RepeatItem>> {
        let Some(repeat) = &node.repeat else {
            return Some(Vec::new());
        };
        let source = self.eval_reference(scope, &repeat.over, node_path, diags)?;
        let IrValue::List(items) = source else {
            diags.push(RenderDiagnostic::new(
                node_path,
                Some(repeat.over.clone()),
                DiagnosticKind::NonListRepeatSource,
                format!(
                    "repeat `over` `{}` resolved to a non-list value",
                    repeat.over
                ),
            ));
            return None;
        };
        let mut out = Vec::with_capacity(items.len());
        // Duplicate-key policy: first occurrence wins; later duplicates
        // are skipped with a diagnostic so stable paths/ElementIds stay
        // unique. Identity is the typed key encoding, so Int(1) and
        // Str("1") are distinct keys.
        let mut seen_keys = std::collections::HashSet::new();
        for (index, item) in items.iter().enumerate() {
            let key_value = match item {
                IrValue::Map(record) => record.get(&repeat.key),
                _ => None,
            };
            let Some(key_value) = key_value else {
                diags.push(RenderDiagnostic::new(
                    node_path,
                    Some(repeat.over.clone()),
                    DiagnosticKind::MissingRepeatKey,
                    format!(
                        "repeat item {index} has no `{}` field for the stable key",
                        repeat.key
                    ),
                ));
                continue;
            };
            if !is_stable_key(key_value) {
                diags.push(RenderDiagnostic::new(
                    node_path,
                    Some(repeat.over.clone()),
                    DiagnosticKind::InvalidRepeatKey,
                    format!(
                        "repeat item {index} key `{}` is not a stable scalar",
                        repeat.key
                    ),
                ));
                continue;
            }
            let encoded = super::diagnostics::encode_repeat_key(key_value);
            if !seen_keys.insert(encoded.clone()) {
                diags.push(RenderDiagnostic::new(
                    node_path,
                    Some(repeat.over.clone()),
                    DiagnosticKind::DuplicateRepeatKey,
                    format!(
                        "duplicate repeat key `{encoded}` at item {index}; skipping (first occurrence wins)"
                    ),
                ));
                continue;
            }
            let mut item_scope = scope.clone();
            item_scope.push_alias(repeat.alias.clone(), item.clone());
            out.push(RepeatItem {
                key: key_value.clone(),
                scope: item_scope,
            });
        }
        Some(out)
    }

    // ------------------------------------------------------------------
    // Visibility
    // ------------------------------------------------------------------

    /// Evaluate `node.visible`.
    ///
    /// - absent -> [`Visibility::Visible`];
    /// - `fn:...` -> [`Visibility::FnPlaceholder`] plus a
    ///   [`DiagnosticKind::FnVisibilityPlaceholder`] warning (Wave 9 renders
    ///   an identified placeholder);
    /// - `@...` -> must resolve to a strict boolean: `true` -> visible,
    ///   `false` -> hidden.
    ///
    /// # Fallback policy and its evidence
    ///
    /// Unresolved, malformed or non-boolean visibility falls back to
    /// [`Visibility::Visible`] **with a diagnostic** — render with an
    /// unresolved indicator rather than hide content on error; truthiness
    /// is never guessed silently. This fallback is **defense in depth for
    /// unvalidated or constructed input and dynamically unknown values
    /// only**; for validated IR it is unreachable in the cases below:
    ///
    /// - *Unresolved/malformed refs* are load errors: docs/ir-data-events.md
    ///   §1 defines `visible` as a `@path` state ref or `fn:name`, scoping
    ///   rule 4 requires declared state paths, `src/validate.rs`
    ///   (`scan_ref`/`check_alias_or_state`) reports violations as
    ///   Error-severity findings, and docs/ir-lifecycle.md §2 states "A
    ///   partially valid IR never renders".
    /// - *Non-boolean direct state refs and `@props.x` holes* are now load
    ///   errors too (maintainer decision, Wave 8 review): `src/validate.rs`
    ///   reports a `TypeMismatch` Error unless the state var is declared
    ///   `bool` or the hole is declared in `props_schema` with type exactly
    ///   `bool` (docs/ir-data-events.md §1, docs/ir-lifecycle.md §2).
    /// - *Dynamically unknown values stay best-effort at render time*:
    ///   `mock`/`api` data, alias-chained `over` refs, option aliases over
    ///   inline `items`, and items missing the referenced field are not
    ///   statically provable (the validator skips them too), so a runtime
    ///   non-boolean can still occur and takes this visible+warning
    ///   fallback.
    pub fn eval_visibility(
        &self,
        node: &Node,
        scope: &EvalScope,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) -> Visibility {
        let Some(visible) = &node.visible else {
            return Visibility::Visible;
        };
        if visible.starts_with("fn:") {
            if FnRef::is_valid(visible) {
                let function = visible["fn:".len()..].to_string();
                diags.push(RenderDiagnostic::new(
                    node_path,
                    Some(visible.clone()),
                    DiagnosticKind::FnVisibilityPlaceholder,
                    format!("`{visible}` needs the Rhai host; rendering an identified placeholder"),
                ));
                return Visibility::FnPlaceholder { function };
            }
            diags.push(RenderDiagnostic::new(
                node_path,
                Some(visible.clone()),
                DiagnosticKind::UnresolvedReference,
                format!("malformed function reference `{visible}`"),
            ));
            return Visibility::Visible;
        }
        if visible.starts_with('@') {
            return match self.eval_reference(scope, visible, node_path, diags) {
                Some(IrValue::Bool(true)) => Visibility::Visible,
                Some(IrValue::Bool(false)) => Visibility::Hidden,
                Some(_) => {
                    diags.push(RenderDiagnostic::new(
                        node_path,
                        Some(visible.clone()),
                        DiagnosticKind::InvalidVisibility,
                        format!("`{visible}` resolved to a non-boolean value"),
                    ));
                    Visibility::Visible
                }
                None => Visibility::Visible,
            };
        }
        diags.push(RenderDiagnostic::new(
            node_path,
            Some(visible.clone()),
            DiagnosticKind::UnresolvedReference,
            format!("`visible` must be an `@...` ref or `fn:...`, found `{visible}`"),
        ));
        Visibility::Visible
    }

    // ------------------------------------------------------------------
    // Initial control presentation inputs
    // ------------------------------------------------------------------

    /// Read the initial `disabled`/`checked`/`value` presentation inputs of
    /// a control node. Bindings win over prop literals (a binding drives
    /// the prop at runtime); unresolved reads record diagnostics and leave
    /// the input `None`. Read-only: no two-way writes.
    pub fn initial_control_state(
        &self,
        node: &Node,
        scope: &EvalScope,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) -> InitialControlState {
        let mut state = InitialControlState::default();

        // disabled: binding first, then the primitive's `disabled` prop.
        if let Some(reference) = node.bindings.get("disabled") {
            state.disabled = self.read_bool_binding(scope, reference, node_path, diags);
        } else if let Some(prop) = disabled_prop(&node.props) {
            state.disabled = self.eval_prop(scope, prop, node_path, diags);
        }

        // checked: the two-way `checked` binding of checkbox/switch.
        if let Some(reference) = node.bindings.get("checked") {
            state.checked = self.read_bool_binding(scope, reference, node_path, diags);
        }

        // value: the two-way `value` binding of text_input/select/slider/radio.
        if let Some(reference) = node.bindings.get("value") {
            state.value = self
                .eval_reference(scope, reference, node_path, diags)
                .or_else(|| {
                    diags.push(RenderDiagnostic::new(
                        node_path,
                        Some(reference.clone()),
                        DiagnosticKind::InvalidBinding,
                        format!("binding `value` -> `{reference}` could not be read"),
                    ));
                    None
                });
        }

        state
    }

    /// Read a bool from a binding ref; a non-boolean result records
    /// [`DiagnosticKind::InvalidBinding`].
    fn read_bool_binding(
        &self,
        scope: &EvalScope,
        reference: &str,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) -> Option<bool> {
        match self.eval_reference(scope, reference, node_path, diags) {
            Some(IrValue::Bool(b)) => Some(b),
            Some(_) => {
                diags.push(RenderDiagnostic::new(
                    node_path,
                    Some(reference.to_string()),
                    DiagnosticKind::InvalidBinding,
                    format!("binding `{reference}` resolved to a non-boolean value"),
                ));
                None
            }
            None => None,
        }
    }
}

/// The `disabled` prop of a primitive node, across the seven primitives
/// that declare it.
fn disabled_prop(props: &Props) -> Option<&Prop<bool>> {
    match props {
        Props::Primitive(PrimitiveProps::Button(p)) => p.disabled.as_ref(),
        Props::Primitive(PrimitiveProps::TextInput(p)) => p.disabled.as_ref(),
        Props::Primitive(PrimitiveProps::Select(p)) => p.disabled.as_ref(),
        Props::Primitive(PrimitiveProps::Checkbox(p)) => p.disabled.as_ref(),
        Props::Primitive(PrimitiveProps::Radio(p)) => p.disabled.as_ref(),
        Props::Primitive(PrimitiveProps::Switch(p)) => p.disabled.as_ref(),
        Props::Primitive(PrimitiveProps::Slider(p)) => p.disabled.as_ref(),
        _ => None,
    }
}

/// Whether a repeat key value is a stable scalar (finite numbers only).
fn is_stable_key(value: &IrValue) -> bool {
    match value {
        IrValue::Str(_) | IrValue::Int(_) | IrValue::Bool(_) => true,
        IrValue::Float(f) => f.is_finite(),
        IrValue::Map(_) | IrValue::List(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::super::eval::support::*;
    use super::super::eval::{EvalScope, child_path, repeat_item_path};
    use super::*;

    // -- repeat expansion -------------------------------------------------

    #[test]
    fn repeat_expands_with_stable_domain_keys_and_alias_scopes() {
        // The real fixture: list.frame.json repeats @data with key "id".
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = frame_of(&workspace, "list.frame.json");
        let ctx = EvalContext::new(&workspace, &themes, "list.frame.json", frame, None);
        let list_node = frame.root.children[0]
            .children
            .iter()
            .find(|n| n.id == "item")
            .unwrap();
        let mut diags = RenderDiagnostics::new();
        let items = ctx
            .expand_repeat(list_node, &EvalScope::new(), "root/list", &mut diags)
            .expect("repeat expands");
        assert_eq!(items.len(), 8);
        // Stable keys come from repeat.key ("id"), in list order.
        let keys: Vec<IrValue> = items.iter().map(|i| i.key().clone()).collect();
        assert_eq!(keys, (1..=8).map(IrValue::Int).collect::<Vec<IrValue>>());
        // The alias scope binds each item record.
        assert_eq!(items[0].scope().alias_count(), 1);
        let mut diags2 = RenderDiagnostics::new();
        assert_eq!(
            ctx.eval_reference(
                items[0].scope(),
                "@row.label",
                "root/list/item[1]",
                &mut diags2
            ),
            Some(IrValue::Str("First item".into()))
        );
        assert!(diags.is_empty() && diags2.is_empty());
    }

    #[test]
    fn nested_repeats_resolve_through_outer_aliases() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let outer: Node = parse_node(
            r#"{ "id": "outer", "type": "container",
                 "repeat": { "over": "@data.users", "as": "u", "key": "id" } }"#,
        );
        let mut diags = RenderDiagnostics::new();
        let items = ctx
            .expand_repeat(&outer, &EvalScope::new(), "root", &mut diags)
            .expect("outer repeat expands");
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].key(), &IrValue::Int(1));
        assert_eq!(items[1].key(), &IrValue::Int(2));

        // The outer alias's nested fields resolve inside the item scope.
        assert_eq!(
            ctx.eval_reference(
                items[1].scope(),
                "@u.address.city",
                "root/outer[int:2]",
                &mut diags
            ),
            Some(IrValue::Str("Arendal".into()))
        );

        // A repeat over a record (not a list) is a diagnosed non-list source.
        let bad_inner: Node = parse_node(
            r#"{ "id": "inner", "type": "container",
                 "repeat": { "over": "@u.address", "as": "t", "key": "city" } }"#,
        );
        let before = diags.len();
        assert!(
            ctx.expand_repeat(
                &bad_inner,
                items[0].scope(),
                "root/outer[int:1]",
                &mut diags
            )
            .is_none()
        );
        assert_eq!(diags.len(), before + 1);
        assert_eq!(
            diags.items().last().unwrap().kind(),
            DiagnosticKind::NonListRepeatSource
        );
    }

    #[test]
    fn repeat_failures_produce_diagnostics_and_skip_bad_items() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let mut frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();

        // Non-list source.
        let not_list: Node = parse_node(
            r#"{ "id": "n", "type": "container",
                 "repeat": { "over": "@data.settings", "as": "s", "key": "theme" } }"#,
        );
        assert!(
            ctx.expand_repeat(&not_list, &EvalScope::new(), "root", &mut diags)
                .is_none()
        );
        assert_eq!(diags.items()[0].kind(), DiagnosticKind::NonListRepeatSource);

        // Unresolvable source: the reference diagnostic, no expansion.
        let unresolved: Node = parse_node(
            r#"{ "id": "n", "type": "container",
                 "repeat": { "over": "@data.nope", "as": "s", "key": "theme" } }"#,
        );
        let before = diags.len();
        assert!(
            ctx.expand_repeat(&unresolved, &EvalScope::new(), "root", &mut diags)
                .is_none()
        );
        assert_eq!(diags.len(), before + 1);
        assert_eq!(
            diags.items().last().unwrap().kind(),
            DiagnosticKind::UnresolvedReference
        );

        // Items missing the key field or holding a non-scalar key are
        // skipped with diagnostics; valid items still expand.
        frame.data = Some(crate::FrameData {
            source: "inline".into(),
            fixtures: None,
            schema: None,
            value: Some(ir(
                r#"[ { "id": 1 }, { "name": "no id" }, { "id": { "complex": true } }, 42 ]"#,
            )),
            endpoint: None,
        });
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mixed: Node = parse_node(
            r#"{ "id": "n", "type": "container",
                 "repeat": { "over": "@data", "as": "m", "key": "id" } }"#,
        );
        let before = diags.len();
        let items = ctx
            .expand_repeat(&mixed, &EvalScope::new(), "root", &mut diags)
            .expect("repeat expands with skips");
        assert_eq!(items.len(), 1, "only the scalar-keyed record survives");
        assert_eq!(items[0].key(), &IrValue::Int(1));
        // Three diagnostics: missing key (record without id + scalar item),
        // non-scalar key (complex map value).
        let kinds: Vec<DiagnosticKind> = diags.items()[before..].iter().map(|d| d.kind()).collect();
        assert!(kinds.contains(&DiagnosticKind::MissingRepeatKey));
        assert!(kinds.contains(&DiagnosticKind::InvalidRepeatKey));
        assert_eq!(diags.len(), before + 3);
    }

    #[test]
    fn repeat_item_paths_use_the_domain_key_not_the_index() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = frame_of(&workspace, "list.frame.json");
        let ctx = EvalContext::new(&workspace, &themes, "list.frame.json", frame, None);
        let list_node = frame.root.children[0]
            .children
            .iter()
            .find(|n| n.id == "item")
            .unwrap();
        let mut diags = RenderDiagnostics::new();
        let items = ctx
            .expand_repeat(list_node, &EvalScope::new(), "root/list", &mut diags)
            .unwrap();
        assert_eq!(
            repeat_item_path("root/list/item", &items[2]),
            "root/list/item[int:3]"
        );
        assert_eq!(
            child_path("root/list/item[int:3]", &list_node.children[0]),
            "root/list/item[int:3]/item-body"
        );
    }

    #[test]
    fn repeat_paths_are_index_independent_for_nonsequential_keys() {
        // Keys that differ from their list index: the path must use the
        // domain key, never the position.
        let (workspace, themes) = example_project("hello_tabs_proto");
        let mut frame = constructed_frame();
        frame.data = Some(crate::FrameData {
            source: "inline".into(),
            fixtures: None,
            schema: None,
            value: Some(ir(r#"[ { "id": 42 }, { "id": 7 }, { "id": 1000 } ]"#)),
            endpoint: None,
        });
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let node: Node = parse_node(
            r#"{ "id": "n", "type": "container",
                 "repeat": { "over": "@data", "as": "m", "key": "id" } }"#,
        );
        let mut diags = RenderDiagnostics::new();
        let items = ctx
            .expand_repeat(&node, &EvalScope::new(), "root", &mut diags)
            .expect("repeat expands");
        assert_eq!(items.len(), 3);
        // Index 0 has key 42, index 1 has key 7: paths follow the keys.
        assert_eq!(repeat_item_path("root/n", &items[0]), "root/n[int:42]");
        assert_eq!(repeat_item_path("root/n", &items[1]), "root/n[int:7]");
        assert_eq!(repeat_item_path("root/n", &items[2]), "root/n[int:1000]");
        assert!(diags.is_empty());
    }

    #[test]
    fn repeat_keys_of_different_scalar_types_are_distinct() {
        // Int(1) and Str("1") are different domain keys: both items are
        // kept and their paths differ.
        let (workspace, themes) = example_project("hello_tabs_proto");
        let mut frame = constructed_frame();
        frame.data = Some(crate::FrameData {
            source: "inline".into(),
            fixtures: None,
            schema: None,
            value: Some(ir(r#"[ { "id": 1 }, { "id": "1" }, { "id": true } ]"#)),
            endpoint: None,
        });
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let node: Node = parse_node(
            r#"{ "id": "n", "type": "container",
                 "repeat": { "over": "@data", "as": "m", "key": "id" } }"#,
        );
        let mut diags = RenderDiagnostics::new();
        let items = ctx
            .expand_repeat(&node, &EvalScope::new(), "root", &mut diags)
            .expect("repeat expands");
        assert_eq!(items.len(), 3, "no cross-type collisions");
        assert_eq!(repeat_item_path("root/n", &items[0]), "root/n[int:1]");
        assert_eq!(repeat_item_path("root/n", &items[1]), "root/n[str:1]");
        assert_eq!(repeat_item_path("root/n", &items[2]), "root/n[bool:true]");
        assert!(diags.is_empty());
    }

    #[test]
    fn repeat_string_keys_are_escaped_in_paths() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let mut frame = constructed_frame();
        frame.data = Some(crate::FrameData {
            source: "inline".into(),
            fixtures: None,
            schema: None,
            value: Some(ir(
                r#"[ { "id": "a[b]" }, { "id": "a:b" }, { "id": "a\\b" } ]"#,
            )),
            endpoint: None,
        });
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let node: Node = parse_node(
            r#"{ "id": "n", "type": "container",
                 "repeat": { "over": "@data", "as": "m", "key": "id" } }"#,
        );
        let mut diags = RenderDiagnostics::new();
        let items = ctx
            .expand_repeat(&node, &EvalScope::new(), "root", &mut diags)
            .expect("repeat expands");
        assert_eq!(items.len(), 3);
        // Brackets, separators and backslashes are escaped; all three
        // paths are distinct.
        assert_eq!(
            repeat_item_path("root/n", &items[0]),
            "root/n[str:a\\[b\\]]"
        );
        assert_eq!(repeat_item_path("root/n", &items[1]), "root/n[str:a\\:b]");
        assert_eq!(repeat_item_path("root/n", &items[2]), "root/n[str:a\\\\b]");
        assert!(diags.is_empty());
    }

    #[test]
    fn duplicate_repeat_keys_are_diagnosed_and_skipped_first_wins() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let mut frame = constructed_frame();
        frame.data = Some(crate::FrameData {
            source: "inline".into(),
            fixtures: None,
            schema: None,
            value: Some(ir(
                r#"[ { "id": 1, "name": "first" }, { "id": 2 }, { "id": 1, "name": "dup" }, { "id": 1 } ]"#,
            )),
            endpoint: None,
        });
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let node: Node = parse_node(
            r#"{ "id": "n", "type": "container",
                 "repeat": { "over": "@data", "as": "m", "key": "id" } }"#,
        );
        let mut diags = RenderDiagnostics::new();
        let items = ctx
            .expand_repeat(&node, &EvalScope::new(), "root", &mut diags)
            .expect("repeat expands with duplicates skipped");
        // First occurrence of key 1 wins; both later duplicates skipped.
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].key(), &IrValue::Int(1));
        assert_eq!(items[1].key(), &IrValue::Int(2));
        // The first item's scope binds the FIRST record (name "first").
        assert_eq!(
            ctx.eval_reference(items[0].scope(), "@m.name", "root/n[int:1]", &mut diags),
            Some(IrValue::Str("first".into()))
        );
        let duplicates = diags.of_kind(DiagnosticKind::DuplicateRepeatKey);
        assert_eq!(duplicates.len(), 2);
        assert!(duplicates.iter().all(|d| d.node_path() == "root"));
    }

    #[test]
    fn node_without_repeat_yields_empty_vec_render_once_contract() {
        // Caller contract: `node.repeat.is_none()` means "render the node
        // once as-is"; the empty vec is never "render nothing".
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let plain: Node = parse_node(r#"{ "id": "n", "type": "container" }"#);
        assert!(plain.repeat.is_none());
        let mut diags = RenderDiagnostics::new();
        let items = ctx
            .expand_repeat(&plain, &EvalScope::new(), "root", &mut diags)
            .expect("no repeat -> empty vec, no error");
        assert!(items.is_empty());
        assert!(diags.is_empty());
    }

    // -- visibility ---------------------------------------------------------

    #[test]
    fn visibility_absent_visible_and_strict_booleans_respected() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let scope = EvalScope::new();

        let plain = parse_node(r#"{ "id": "n", "type": "container" }"#);
        assert_eq!(
            ctx.eval_visibility(&plain, &scope, "root/n", &mut diags),
            Visibility::Visible
        );

        let shown = parse_node(r#"{ "id": "n", "type": "container", "visible": "@ui.open" }"#);
        assert_eq!(
            ctx.eval_visibility(&shown, &scope, "root/n", &mut diags),
            Visibility::Visible
        );

        // Undeclared path (unvalidated input: the loader rejects this as a
        // BadBinding load error): unresolved -> visible fallback + diagnostic.
        let hidden = parse_node(r#"{ "id": "n", "type": "container", "visible": "@ui.closed" }"#);
        assert_eq!(
            ctx.eval_visibility(&hidden, &scope, "root/n", &mut diags),
            Visibility::Visible
        );
        assert_eq!(
            diags.items().last().unwrap().kind(),
            DiagnosticKind::UnresolvedReference
        );

        // A declared false default hides the node.
        let mut frame = constructed_frame();
        frame.state.insert(
            "ui.closed".to_string(),
            crate::StateVar {
                kind: "bool".into(),
                default: IrValue::Bool(false),
            },
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        assert_eq!(
            ctx.eval_visibility(&hidden, &scope, "root/n", &mut diags),
            Visibility::Hidden
        );
    }

    #[test]
    fn fn_visibility_yields_an_identified_placeholder() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let node = parse_node(r#"{ "id": "n", "type": "container", "visible": "fn:has_error" }"#);
        let visibility = ctx.eval_visibility(&node, &EvalScope::new(), "root/n", &mut diags);
        assert_eq!(
            visibility,
            Visibility::FnPlaceholder {
                function: "has_error".to_string()
            }
        );
        let d = diags.items().last().unwrap();
        assert_eq!(d.kind(), DiagnosticKind::FnVisibilityPlaceholder);
        assert_eq!(d.node_path(), "root/n");
        assert_eq!(d.reference(), Some("fn:has_error"));
    }

    /// Defense-in-depth fallback for UNVALIDATED or constructed input: these
    /// frames would be load errors under `src/validate.rs` (non-boolean
    /// direct state ref, malformed `visible`), but the renderer must never
    /// panic or guess truthiness on them — visible + warning instead.
    /// Dynamically unknown values (mock/api data, unresolvable refs) take
    /// the same fallback at runtime.
    #[test]
    fn unvalidated_non_boolean_and_malformed_visibility_fall_back_to_visible_with_warnings() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        // @ui.count resolves to an integer, not a bool: strict booleans only.
        let node = parse_node(r#"{ "id": "n", "type": "container", "visible": "@ui.count" }"#);
        assert_eq!(
            ctx.eval_visibility(&node, &EvalScope::new(), "root/n", &mut diags),
            Visibility::Visible
        );
        assert_eq!(
            diags.items().last().unwrap().kind(),
            DiagnosticKind::InvalidVisibility
        );

        let node = parse_node(r#"{ "id": "n", "type": "container", "visible": "yes" }"#);
        assert_eq!(
            ctx.eval_visibility(&node, &EvalScope::new(), "root/n", &mut diags),
            Visibility::Visible
        );
        assert_eq!(
            diags.items().last().unwrap().kind(),
            DiagnosticKind::UnresolvedReference
        );
    }

    // -- initial control state ---------------------------------------------

    #[test]
    fn initial_control_state_reads_bindings_and_prop_defaults() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let scope = EvalScope::new();

        // text_input with a two-way value binding and a disabled prop.
        let input: Node = parse_node(
            r#"{ "id": "email", "type": "text_input",
                 "props": { "text_input": { "disabled": true } },
                 "bindings": { "value": "@form.email" } }"#,
        );
        let state = ctx.initial_control_state(&input, &scope, "root/email", &mut diags);
        assert_eq!(state.disabled(), Some(true));
        assert_eq!(state.value(), Some(&IrValue::Str("ada@example.com".into())));
        assert_eq!(state.checked(), None);

        // checkbox with a checked binding resolving to a bool default.
        let checkbox: Node = parse_node(
            r#"{ "id": "open", "type": "checkbox",
                 "bindings": { "checked": "@ui.open" } }"#,
        );
        let state = ctx.initial_control_state(&checkbox, &scope, "root/open", &mut diags);
        assert_eq!(state.checked(), Some(true));
        assert_eq!(state.disabled(), None);

        // A checked binding resolving to a non-bool: InvalidBinding.
        let bad: Node = parse_node(
            r#"{ "id": "bad", "type": "checkbox",
                 "bindings": { "checked": "@ui.count" } }"#,
        );
        let before = diags.len();
        let state = ctx.initial_control_state(&bad, &scope, "root/bad", &mut diags);
        assert_eq!(state.checked(), None);
        assert_eq!(diags.len(), before + 1);
        assert_eq!(
            diags.items().last().unwrap().kind(),
            DiagnosticKind::InvalidBinding
        );

        // A binding on an undeclared path: unresolved diagnostic, None.
        let missing: Node = parse_node(
            r#"{ "id": "m", "type": "text_input",
                 "bindings": { "value": "@form.nope" } }"#,
        );
        let before = diags.len();
        let state = ctx.initial_control_state(&missing, &scope, "root/m", &mut diags);
        assert_eq!(state.value(), None);
        assert!(diags.len() > before);
    }

    #[test]
    fn initial_control_state_prefers_bindings_over_prop_literals() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let mut frame = constructed_frame();
        frame.state.insert(
            "ui.closed".to_string(),
            crate::StateVar {
                kind: "bool".into(),
                default: IrValue::Bool(false),
            },
        );
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        // disabled prop literal true, but the binding resolves to false:
        // the binding drives the prop at runtime and wins.
        let node: Node = parse_node(
            r#"{ "id": "b", "type": "button",
                 "props": { "button": { "disabled": true } },
                 "bindings": { "disabled": "@ui.closed" } }"#,
        );
        let state = ctx.initial_control_state(&node, &EvalScope::new(), "root/b", &mut diags);
        assert_eq!(state.disabled(), Some(false));
    }
}
