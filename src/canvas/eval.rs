//! Wave 8: pure static evaluation of one frame for the canvas renderer.
//!
//! This module is the evaluation half of the renderer-foundation seam that
//! Wave 9 consumes for structural GPUI rendering. It is **pure**: no GPUI
//! window, no element tree, no pointer/keyboard work, no state mutation and
//! no Rhai execution. It reads the loaded project/workspace, one frame, the
//! placement that instantiates it, the effective theme ref and viewport
//! (reusing [`super::board_canvas`]'s rules rather than duplicating them),
//! the frame's inline data, the declared state defaults, and the
//! frame-local/project component registries. Node-level evaluation (repeat
//! expansion, visibility, initial control state) lives in
//! [`super::eval_nodes`].
//!
//! # What is evaluated
//!
//! - **Literals and the `Prop`/`IrValue` representations**: `Prop::Value`
//!   passes through; `Prop::Hole` (`@props.x`) and `Prop::Ref` (`@...`)
//!   resolve against the scope (see [`EvalContext::eval_prop`]).
//! - **`@data` references**, including the bare `@data` root alias
//!   (docs/ir-data-events.md §1): `@data` addresses the whole inline value,
//!   `@data.<path>` walks map fields (and numeric list indices).
//! - **State paths**: any other `@<path>` resolves against the read-only
//!   [`BindingContext`], initialised from the frame's declared state
//!   defaults. Bindings are read-only: nothing here mutates state.
//! - **Repeat aliases**: scopes bind `repeat.as` to each item record (see
//!   [`super::eval_nodes`]), so nested refs like `@row.label` or
//!   `@i.children` (nested record fields) resolve here, innermost first.
//!
//! # Fallback policy (ownership)
//!
//! Every failure records a [`RenderDiagnostic`] with a stable node path and
//! returns a documented fallback — never a panic, never a silent arbitrary
//! value:
//!
//! - unresolved/malformed refs and unsupported scopes (`@option.*`,
//!   `@events.x`, `@props.x` outside an instance expansion, `fn:` refs) ->
//!   the value is absent and the diagnostic names the reason;
//! - `mock`/`api` data sources -> data refs report
//!   [`DiagnosticKind::UnsupportedDataSource`] (only `inline` data is
//!   readable statically);
//! - `$...` token refs pass through unchanged: token resolution belongs to
//!   [`super::presentation`].
//!
//! Component instance expansion (Wave 11) lives in
//! [`super::eval_components`]: it resolves the instance props in the
//! instance's scope and enters an expansion scope (props + chain) through
//! [`EvalScope::enter_expansion`]. Frame states and breakpoints remain
//! Wave 11 work; `image` paints since issue #36 (planned in
//! [`super::frame_plan::plan_image`]) and `overlay`
//! paints since the overlay step (static placement-level layer,
//! [`super::frame_plan::plan_overlay`]) — `button` paints since the
//! primitive-defaults step (built-in base
//! measures in [`super::primitive_defaults`], planned in
//! [`super::frame_plan`]), `text_input`/`select` since the leaf-controls
//! step (their initial values read through [`super::eval_nodes`]), and
//! `checkbox`/`radio`/`switch`/`slider` since the composite-controls
//! step. This module does not claim them.

use super::board_canvas;
use super::diagnostics::{
    DiagnosticKind, RenderDiagnostic, RenderDiagnostics, join_node_path, join_repeat_path,
};
use crate::values::{FnRef, RefScope, classify_ref};
use crate::{
    Component, Frame, IrValue, Node, Placement, Prop, ThemeRef, ThemeSet, Viewport, Workspace,
};
use std::collections::BTreeMap;

/// Read-only binding context: state path -> current value.
///
/// Initialised from the frame's declared state defaults
/// ([`BindingContext::from_frame`]); a constructed context
/// ([`BindingContext::from_values`]) lets tests and later runtime waves
/// supply values. There is deliberately no mutation API: static evaluation
/// never writes state.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BindingContext {
    values: BTreeMap<String, IrValue>,
}

impl BindingContext {
    /// Initial context: every declared state var's `default` value.
    pub fn from_frame(frame: &Frame) -> Self {
        let values = frame
            .state
            .iter()
            .map(|(path, var)| (path.clone(), var.default.clone()))
            .collect();
        Self { values }
    }

    /// Construct a context from explicit values (tests, future runtime).
    pub fn from_values(values: BTreeMap<String, IrValue>) -> Self {
        Self { values }
    }

    /// The value at a state path, when declared.
    pub fn get(&self, path: &str) -> Option<&IrValue> {
        self.values.get(path)
    }

    /// Number of bound paths.
    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// Whether no path is bound.
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
}

/// Name-resolution scope of one evaluation pass.
///
/// Holds the enclosing repeat/select-option alias bindings (innermost
/// last) and, inside a component instance expansion (Wave 11), the
/// instance's resolved props map that fills `@props.x` holes plus the
/// expansion chain (the component names whose expansion this scope is
/// inside, outermost first) that cycle detection checks. Frame-level
/// evaluation leaves `props` empty and the chain empty, so a `@props.x`
/// ref there reports [`DiagnosticKind::MissingHoleContext`] instead of
/// guessing.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EvalScope {
    aliases: Vec<(String, IrValue)>,
    props: Option<BTreeMap<String, IrValue>>,
    expansions: Vec<String>,
}

impl EvalScope {
    /// Empty scope: no aliases, no component props, no expansion chain.
    pub fn new() -> Self {
        Self::default()
    }

    /// Scope inside a component instance expansion: `@props.x` holes
    /// resolve against `props`.
    pub fn with_props(props: BTreeMap<String, IrValue>) -> Self {
        Self {
            aliases: Vec::new(),
            props: Some(props),
            expansions: Vec::new(),
        }
    }

    /// The scope of one component instance expansion (Wave 11): this
    /// scope plus the instance's resolved props (replacing any enclosing
    /// instance's props — a body's `@props.x` holes belong to its own
    /// component) and the expansion chain link used for cycle detection.
    /// Enclosing repeat aliases stay bound: component bodies resolve
    /// state/data/alias refs at the using frame (docs/ir-data-events.md §1).
    pub(crate) fn enter_expansion(
        &self,
        component: &str,
        props: BTreeMap<String, IrValue>,
    ) -> Self {
        let mut scope = self.clone();
        scope.props = Some(props);
        scope.expansions.push(component.to_string());
        scope
    }

    /// Bind one repeat alias to its item record (innermost scope).
    pub fn push_alias(&mut self, alias: impl Into<String>, value: IrValue) {
        self.aliases.push((alias.into(), value));
    }

    /// Number of alias bindings, innermost last.
    pub fn alias_count(&self) -> usize {
        self.aliases.len()
    }

    /// Whether the scope carries component instance props.
    pub fn has_props(&self) -> bool {
        self.props.is_some()
    }

    /// The component expansion chain this scope is inside (outermost
    /// first); empty at frame level. Cycle detection refuses an instance
    /// whose component name is already on the chain.
    pub fn expansion_chain(&self) -> &[String] {
        &self.expansions
    }

    /// Look up an alias binding, innermost first.
    pub(crate) fn find_alias(&self, name: &str) -> Option<&IrValue> {
        self.aliases
            .iter()
            .rev()
            .find(|(alias, _)| alias == name)
            .map(|(_, value)| value)
    }
}

/// One expanded repeat item: the stable domain key from `repeat.key` plus
/// the scope with `repeat.as` bound to the item record. Produced by
/// [`super::eval_nodes::EvalContext::expand_repeat`].
#[derive(Debug, Clone, PartialEq)]
pub struct RepeatItem {
    pub(crate) key: IrValue,
    pub(crate) scope: EvalScope,
}

impl RepeatItem {
    /// The stable domain key (a scalar `IrValue`), never a list index.
    pub fn key(&self) -> &IrValue {
        &self.key
    }

    /// The scope of this item: enclosing scope plus the alias binding.
    pub fn scope(&self) -> &EvalScope {
        &self.scope
    }
}

/// Static evaluation context of one frame placement.
///
/// Borrows the loaded workspace and theme set; owns the derived effective
/// theme ref, effective viewport and the read-only binding context. All
/// evaluation entry points take a [`RenderDiagnostics`] collector and never
/// panic on malformed or unresolved IR.
pub struct EvalContext<'a> {
    pub(crate) workspace: &'a Workspace,
    pub(crate) themes: &'a ThemeSet,
    pub(crate) frame_path: &'a str,
    pub(crate) frame: &'a Frame,
    pub(crate) placement: Option<&'a Placement>,
    pub(crate) theme_ref: ThemeRef,
    pub(crate) viewport: Viewport,
    pub(crate) bindings: BindingContext,
    /// The resolved assets root directory (project directory +
    /// `project.assets_root`) for `image.src` resolution (issue #36).
    /// `None` when the open project has no filesystem assets root (no
    /// `assets_root` declared, or a store-opened project without a source
    /// directory) — image srcs then diagnose `InvalidImageSrc`.
    pub(crate) assets_root: Option<std::path::PathBuf>,
}

impl<'a> EvalContext<'a> {
    /// Build the context of `frame` as instantiated by `placement` (when
    /// the frame is placed on a board). Without a placement, the frame's
    /// own theme and viewport apply. Effective theme ref and viewport reuse
    /// [`board_canvas::effective_theme_ref`] and
    /// [`board_canvas::effective_viewport`] so the canvas and this
    /// foundation cannot diverge.
    pub fn new(
        workspace: &'a Workspace,
        themes: &'a ThemeSet,
        frame_path: &'a str,
        frame: &'a Frame,
        placement: Option<&'a Placement>,
    ) -> Self {
        let theme_ref = match placement {
            Some(placement) => board_canvas::effective_theme_ref(placement, frame),
            None => frame.theme.clone(),
        };
        let viewport = match placement {
            Some(placement) => board_canvas::effective_viewport(placement, frame),
            None => frame.viewport.clone(),
        };
        Self {
            workspace,
            themes,
            frame_path,
            frame,
            placement,
            theme_ref,
            viewport,
            bindings: BindingContext::from_frame(frame),
            assets_root: None,
        }
    }

    /// Replace the binding context (builder; tests and later runtime
    /// waves). The context stays read-only afterwards.
    pub fn with_binding_context(mut self, bindings: BindingContext) -> Self {
        self.bindings = bindings;
        self
    }

    /// Set the resolved assets root directory for `image.src` resolution
    /// (builder; issue #36). The context stays read-only afterwards.
    pub fn with_assets_root(mut self, assets_root: Option<std::path::PathBuf>) -> Self {
        self.assets_root = assets_root;
        self
    }

    /// The resolved assets root directory, when the open project has one.
    pub fn assets_root(&self) -> Option<&std::path::Path> {
        self.assets_root.as_deref()
    }

    /// The loaded workspace.
    pub fn workspace(&self) -> &'a Workspace {
        self.workspace
    }

    /// The loaded theme set (token resolution lives in presentation).
    pub fn themes(&self) -> &'a ThemeSet {
        self.themes
    }

    /// Workspace-relative path of the frame document.
    pub fn frame_path(&self) -> &'a str {
        self.frame_path
    }

    /// The frame being evaluated.
    pub fn frame(&self) -> &'a Frame {
        self.frame
    }

    /// The placement that instantiates the frame, when placed on a board.
    pub fn placement(&self) -> Option<&'a Placement> {
        self.placement
    }

    /// Effective theme ref (frame theme, placement mode override).
    pub fn theme_ref(&self) -> &ThemeRef {
        &self.theme_ref
    }

    /// Effective viewport (placement override or frame viewport).
    pub fn viewport(&self) -> &Viewport {
        &self.viewport
    }

    /// Effective viewport size in px.
    pub fn viewport_size(&self) -> (u32, u32) {
        self.viewport.size()
    }

    /// The read-only binding context (initial state defaults).
    pub fn bindings(&self) -> &BindingContext {
        &self.bindings
    }

    /// The frame's inline data root, when `data.source` is `"inline"`.
    ///
    /// `mock`/`api` sources are not readable statically; callers detect that
    /// through [`EvalContext::unsupported_data_source`].
    pub fn inline_data(&self) -> Option<&'a IrValue> {
        let data = self.frame.data.as_ref()?;
        if data.source != "inline" {
            return None;
        }
        data.value.as_ref()
    }

    /// The frame's declared data source kind when static evaluation cannot
    /// read it (`mock`, `api`, or any non-`inline` source).
    pub fn unsupported_data_source(&self) -> Option<&str> {
        let data = self.frame.data.as_ref()?;
        (data.source != "inline").then_some(data.source.as_str())
    }

    /// Component lookup with the documented resolution order: frame-local
    /// `components` first, then the project registries. Primitives are the
    /// caller's concern (a primitive name is not a component).
    pub fn find_component(&self, name: &str) -> Option<&'a Component> {
        if let Some(component) = self.frame.components.get(name) {
            return Some(component);
        }
        self.workspace
            .registries
            .iter()
            .find_map(|(_, registry)| registry.components.get(name))
    }

    // ------------------------------------------------------------------
    // Reference evaluation
    // ------------------------------------------------------------------

    /// Resolve one reference string (`@...` or `fn:...`) in `scope`.
    ///
    /// Returns the resolved value, or `None` after recording a diagnostic.
    /// `$...` token refs pass through unchanged (token resolution belongs to
    /// `super::presentation`). Resolution order follows docs/ir-data-events.md
    /// §1, innermost scope first: `@data` (inline root and paths), `@props.x`
    /// holes (only inside a component instance expansion), `@events.x` and
    /// `@option.*` (unsupported here), repeat aliases (innermost first, with
    /// nested record fields), then frame state paths.
    pub fn eval_reference(
        &self,
        scope: &EvalScope,
        reference: &str,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) -> Option<IrValue> {
        if reference.starts_with('$') {
            // Token ref: presentation resolves it through the theme set.
            return Some(IrValue::Str(reference.to_string()));
        }
        if reference.starts_with("fn:") {
            let kind = if FnRef::is_valid(reference) {
                DiagnosticKind::UnsupportedFunction
            } else {
                DiagnosticKind::UnresolvedReference
            };
            diags.push(RenderDiagnostic::new(
                node_path,
                Some(reference.to_string()),
                kind,
                format!("`{reference}` is not executable by static evaluation"),
            ));
            return None;
        }
        let Some(scope_kind) = classify_ref(reference) else {
            diags.push(RenderDiagnostic::new(
                node_path,
                Some(reference.to_string()),
                DiagnosticKind::UnresolvedReference,
                format!("malformed reference `{reference}`"),
            ));
            return None;
        };
        let rest = reference.strip_prefix('@')?;
        match scope_kind {
            RefScope::DataRef => self.eval_data_ref(rest, reference, node_path, diags),
            RefScope::PropsHole => {
                let name = &rest["props.".len()..];
                match &scope.props {
                    None => {
                        diags.push(RenderDiagnostic::new(
                            node_path,
                            Some(reference.to_string()),
                            DiagnosticKind::MissingHoleContext,
                            format!(
                                "`{reference}` is a component hole outside an instance expansion"
                            ),
                        ));
                        None
                    }
                    Some(props) => match props.get(name) {
                        Some(value) => Some(value.clone()),
                        None => {
                            diags.push(RenderDiagnostic::new(
                                node_path,
                                Some(reference.to_string()),
                                DiagnosticKind::UnresolvedReference,
                                format!("component prop `{name}` is not provided by the instance"),
                            ));
                            None
                        }
                    },
                }
            }
            RefScope::EventsHole => {
                diags.push(RenderDiagnostic::new(
                    node_path,
                    Some(reference.to_string()),
                    DiagnosticKind::UnsupportedEventsHole,
                    format!("`{reference}` is an event hole; events are not executed"),
                ));
                None
            }
            RefScope::OptionRef => {
                diags.push(RenderDiagnostic::new(
                    node_path,
                    Some(reference.to_string()),
                    DiagnosticKind::UnsupportedOptionRef,
                    format!("`{reference}` is a select-option template ref (Wave 12)"),
                ));
                None
            }
            RefScope::AliasOrState => {
                let mut segments = rest.split('.');
                let first = segments.next().unwrap_or_default();
                let trailing: Vec<&str> = segments.collect();
                if let Some(bound) = scope.find_alias(first) {
                    return match resolve_path(bound, &trailing) {
                        Some(value) => Some(value.clone()),
                        None => {
                            diags.push(RenderDiagnostic::new(
                                node_path,
                                Some(reference.to_string()),
                                DiagnosticKind::UnresolvedReference,
                                format!(
                                    "`{reference}` does not resolve inside alias `@{first}` ({})",
                                    shape(bound)
                                ),
                            ));
                            None
                        }
                    };
                }
                // No alias matches: a frame state ref.
                match self.bindings.get(rest) {
                    Some(value) => Some(value.clone()),
                    None => {
                        diags.push(RenderDiagnostic::new(
                            node_path,
                            Some(reference.to_string()),
                            DiagnosticKind::UnresolvedReference,
                            format!("state path `{rest}` is not declared in the frame state"),
                        ));
                        None
                    }
                }
            }
            RefScope::Token | RefScope::Fn => unreachable!("handled above"),
        }
    }

    /// `@data` / `@data.<path>` against the inline data root.
    fn eval_data_ref(
        &self,
        rest: &str,
        reference: &str,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) -> Option<IrValue> {
        let Some(root) = self.inline_data() else {
            let (kind, message) = match self.unsupported_data_source() {
                Some(source) => (
                    DiagnosticKind::UnsupportedDataSource,
                    format!(
                        "`{reference}` needs frame data with source `{source}`; only `inline` data is readable statically"
                    ),
                ),
                None => (
                    DiagnosticKind::UnresolvedReference,
                    format!("`{reference}` but the frame declares no data"),
                ),
            };
            diags.push(RenderDiagnostic::new(
                node_path,
                Some(reference.to_string()),
                kind,
                message,
            ));
            return None;
        };
        if rest == "data" {
            // Bare `@data`: the inline root itself (a list or a map).
            return Some(root.clone());
        }
        let path = &rest["data.".len()..];
        let segments: Vec<&str> = path.split('.').collect();
        match resolve_path(root, &segments) {
            Some(value) => Some(value.clone()),
            None => {
                diags.push(RenderDiagnostic::new(
                    node_path,
                    Some(reference.to_string()),
                    DiagnosticKind::UnresolvedReference,
                    format!("`{reference}` does not resolve in the inline data"),
                ));
                None
            }
        }
    }

    /// Evaluate a style/prop `IrValue`: `@...`/`fn:` strings resolve through
    /// [`EvalContext::eval_reference`]; `$...` token refs, literals and the
    /// scalar leaves pass through; maps and lists are evaluated recursively
    /// (composite fields may themselves hold refs).
    ///
    /// Returns `None` when any nested ref fails to resolve (the diagnostic
    /// is already recorded).
    pub fn eval_ir_value(
        &self,
        scope: &EvalScope,
        value: &IrValue,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) -> Option<IrValue> {
        match value {
            IrValue::Str(s) if s.starts_with('@') || s.starts_with("fn:") => {
                self.eval_reference(scope, s, node_path, diags)
            }
            IrValue::Map(map) => {
                let mut out = BTreeMap::new();
                for (key, inner) in map {
                    out.insert(
                        key.clone(),
                        self.eval_ir_value(scope, inner, node_path, diags)?,
                    );
                }
                Some(IrValue::Map(out))
            }
            IrValue::List(list) => {
                let mut out = Vec::with_capacity(list.len());
                for inner in list {
                    out.push(self.eval_ir_value(scope, inner, node_path, diags)?);
                }
                Some(IrValue::List(out))
            }
            other => Some(other.clone()),
        }
    }

    /// Evaluate a typed prop: `Prop::Value` passes through; `Prop::Hole`
    /// (`@props.x`) and `Prop::Ref` (`@...`) resolve in `scope` and are read
    /// as `T`. A resolved value of the wrong shape records a
    /// [`DiagnosticKind::TypeMismatch`] and yields `None`.
    pub fn eval_prop<T: serde::de::DeserializeOwned + Clone>(
        &self,
        scope: &EvalScope,
        prop: &Prop<T>,
        node_path: &str,
        diags: &mut RenderDiagnostics,
    ) -> Option<T> {
        let value = match prop {
            Prop::Value(value) => return Some(value.clone()),
            Prop::Hole(hole) | Prop::Ref(hole) => {
                self.eval_reference(scope, hole, node_path, diags)?
            }
        };
        match value.to_typed::<T>() {
            Ok(typed) => Some(typed),
            Err(err) => {
                diags.push(RenderDiagnostic::new(
                    node_path,
                    Some(prop_reference(prop).to_string()),
                    DiagnosticKind::TypeMismatch,
                    format!("resolved prop value does not read as the declared type: {err}"),
                ));
                None
            }
        }
    }
}

/// The reference string of a prop, for diagnostics.
pub(crate) fn prop_reference<T>(prop: &Prop<T>) -> &str {
    match prop {
        Prop::Value(_) => "<literal>",
        Prop::Hole(h) | Prop::Ref(h) => h.as_str(),
    }
}

/// Walk `segments` through maps (field names) and lists (numeric indices).
pub(crate) fn resolve_path<'v>(mut value: &'v IrValue, segments: &[&str]) -> Option<&'v IrValue> {
    for segment in segments {
        value = match value {
            IrValue::Map(map) => map.get(*segment)?,
            IrValue::List(list) => list.get(segment.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(value)
}

/// Shape word of a value, for error messages.
pub(crate) fn shape(value: &IrValue) -> &'static str {
    match value {
        IrValue::Str(_) => "a string",
        IrValue::Int(_) => "an integer",
        IrValue::Float(_) => "a float",
        IrValue::Bool(_) => "a boolean",
        IrValue::Map(_) => "a record",
        IrValue::List(_) => "a list",
    }
}

/// Stable node path of a child: `parent/child_id`.
pub fn child_path(parent: &str, node: &Node) -> String {
    join_node_path(parent, &node.id)
}

/// Stable node path of one repeat item, keyed by its domain key.
pub fn repeat_item_path(parent: &str, item: &RepeatItem) -> String {
    join_repeat_path(parent, &item.key)
}

#[cfg(test)]
pub(crate) mod support {
    use super::*;
    use crate::document::Document;
    use crate::loader::load_project;
    use std::path::Path;

    pub(crate) fn example_project(name: &str) -> (Workspace, ThemeSet) {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("examples")
            .join(name);
        let workspace = load_project(&dir).expect("load example project");
        let themes = ThemeSet::new(&workspace.themes).expect("build theme set");
        (workspace, themes)
    }

    pub(crate) fn frame_of<'a>(workspace: &'a Workspace, path: &str) -> &'a Frame {
        &workspace
            .frames
            .iter()
            .find(|(p, _)| p == path)
            .unwrap_or_else(|| panic!("frame {path} not found"))
            .1
    }

    /// A constructed frame with inline data and state defaults, for edge
    /// cases the examples do not cover. Expected values below are derived
    /// from this fixture, not from the implementation.
    pub(crate) fn constructed_frame() -> Frame {
        let doc: Document = serde_json::from_str(
            r#"{
                "Frame": {
                    "id": "constructed",
                    "theme": { "name": "brand", "mode": "light" },
                    "viewport": { "width": 800, "height": 600 },
                    "data": { "source": "inline", "value": {
                        "users": [
                            { "id": 1, "name": "Ada", "address": { "city": "Lisbon" }, "tags": ["a", "b"] },
                            { "id": 2, "name": "Grace", "address": { "city": "Arendal" }, "tags": [] }
                        ],
                        "settings": { "theme": "dark", "nested": { "deep": true } }
                    } },
                    "state": {
                        "form.email": { "type": "string", "default": "ada@example.com" },
                        "ui.open": { "type": "bool", "default": true },
                        "ui.count": { "type": "number", "default": 3 }
                    },
                    "root": { "id": "root", "type": "page" }
                }
            }"#,
        )
        .unwrap();
        let Document::Frame(frame) = doc else {
            panic!("expected Frame");
        };
        *frame
    }

    pub(crate) fn constructed_ctx<'a>(
        workspace: &'a Workspace,
        themes: &'a ThemeSet,
        frame: &'a Frame,
    ) -> EvalContext<'a> {
        EvalContext::new(workspace, themes, "constructed.frame.json", frame, None)
    }

    pub(crate) fn parse_node(json: &str) -> Node {
        serde_json::from_str(json).unwrap()
    }

    pub(crate) fn ir(json: &str) -> IrValue {
        serde_json::from_str(json).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::support::*;
    use super::*;
    use crate::values::Position;

    // -- construction and effective inputs ------------------------------

    #[test]
    fn context_uses_frame_theme_and_viewport_without_a_placement() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = frame_of(&workspace, "hello.frame.json");
        let ctx = EvalContext::new(&workspace, &themes, "hello.frame.json", frame, None);
        assert_eq!(
            (ctx.theme_ref().name.as_str(), ctx.theme_ref().mode.as_str()),
            ("brand", "light")
        );
        assert_eq!(ctx.viewport_size(), (390, 844)); // mobile preset, docs/ir-project.md §2
        assert_eq!(ctx.frame_path(), "hello.frame.json");
        assert!(ctx.placement().is_none());
    }

    #[test]
    fn context_applies_placement_mode_and_viewport_overrides() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = frame_of(&workspace, "hello.frame.json");
        let board = &workspace
            .boards
            .iter()
            .find(|(p, _)| p == "hello.board.json")
            .unwrap()
            .1;
        let placement = &board.frames[1]; // hello-watch: explicit 396x484 viewport
        let ctx = EvalContext::new(
            &workspace,
            &themes,
            "hello.frame.json",
            frame,
            Some(placement),
        );
        assert_eq!(ctx.viewport_size(), (396, 484));
        assert_eq!(ctx.placement().map(|p| p.id.as_str()), Some("hello-watch"));

        let placement = Placement {
            id: "p".into(),
            frame: "hello.frame.json".into(),
            position: Position { x: 0, y: 0 },
            viewport: None,
            mode: Some("dark".into()),
            state: None,
        };
        let ctx = EvalContext::new(
            &workspace,
            &themes,
            "hello.frame.json",
            frame,
            Some(&placement),
        );
        assert_eq!(ctx.theme_ref().mode, "dark");
        assert_eq!(ctx.viewport_size(), (390, 844)); // frame viewport, no override
    }

    #[test]
    fn binding_context_reads_state_defaults_and_stays_read_only() {
        let (workspace, themes) = example_project("component_catalog_proto");
        let frame = frame_of(&workspace, "catalog.frame.json");
        let ctx = EvalContext::new(&workspace, &themes, "catalog.frame.json", frame, None);
        let bindings = ctx.bindings();
        assert!(!bindings.is_empty());
        assert!(matches!(bindings.get("form.email"), Some(IrValue::Str(_))));
        assert_eq!(bindings.get("form.nonexistent"), None); // absent, not a guess

        let mut values = BTreeMap::new();
        values.insert("ui.open".to_string(), IrValue::Bool(false));
        let frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame)
            .with_binding_context(BindingContext::from_values(values));
        assert_eq!(ctx.bindings().get("ui.open"), Some(&IrValue::Bool(false)));
        assert_eq!(ctx.bindings().len(), 1);
    }

    #[test]
    fn component_lookup_prefers_frame_local_over_project() {
        let (workspace, themes) = example_project("component_catalog_proto");
        let frame = frame_of(&workspace, "catalog.frame.json");
        let ctx = EvalContext::new(&workspace, &themes, "catalog.frame.json", frame, None);
        assert!(ctx.find_component("box").is_some()); // frame-local
        assert!(ctx.find_component("table").is_some()); // frame-local
        assert!(ctx.find_component("nope").is_none());
    }

    // -- @data refs ------------------------------------------------------

    #[test]
    fn bare_data_ref_addresses_the_inline_root() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = frame_of(&workspace, "list.frame.json");
        let ctx = EvalContext::new(&workspace, &themes, "list.frame.json", frame, None);
        let mut diags = RenderDiagnostics::new();
        let value = ctx
            .eval_reference(&EvalScope::new(), "@data", "root", &mut diags)
            .expect("bare @data resolves");
        // list.frame.json declares the inline root as a list of 8 records.
        let IrValue::List(items) = value else {
            panic!("expected the inline root list");
        };
        assert_eq!(items.len(), 8);
        assert!(diags.is_empty());
    }

    #[test]
    fn data_ref_walks_collections_nested_records_and_list_indices() {
        let (workspace, themes) = example_project("component_catalog_proto");
        let frame = frame_of(&workspace, "catalog.frame.json");
        let ctx = EvalContext::new(&workspace, &themes, "catalog.frame.json", frame, None);
        let mut diags = RenderDiagnostics::new();
        let scope = EvalScope::new();

        let value = ctx
            .eval_reference(&scope, "@data.alerts", "root", &mut diags)
            .expect("@data.alerts resolves");
        let IrValue::List(alerts) = value else {
            panic!("expected alerts list");
        };
        assert_eq!(alerts.len(), 4); // per the catalog fixture

        // Numeric segment indexes a list; nested map fields walk records.
        let value = ctx
            .eval_reference(&scope, "@data.alerts.0.title", "root", &mut diags)
            .expect("nested ref resolves");
        assert_eq!(value, IrValue::Str("Heads up".into()));

        // Constructed frame: map-of-maps collection, nested field walk.
        let frame2 = constructed_frame();
        let ctx2 = constructed_ctx(&workspace, &themes, &frame2);
        let value = ctx2
            .eval_reference(&scope, "@data.settings.nested.deep", "root", &mut diags)
            .expect("nested map ref resolves");
        assert_eq!(value, IrValue::Bool(true));
        assert!(diags.is_empty());
    }

    #[test]
    fn data_ref_failures_are_diagnostics_not_panics() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = frame_of(&workspace, "list.frame.json");
        let ctx = EvalContext::new(&workspace, &themes, "list.frame.json", frame, None);
        let mut diags = RenderDiagnostics::new();
        let scope = EvalScope::new();

        assert!(
            ctx.eval_reference(&scope, "@data.nope", "root/n", &mut diags)
                .is_none()
        );
        let d = &diags.items()[0];
        assert_eq!(d.kind(), DiagnosticKind::UnresolvedReference);
        assert_eq!(d.node_path(), "root/n");
        assert_eq!(d.reference(), Some("@data.nope"));

        assert!(
            ctx.eval_reference(&scope, "@data.", "root/n", &mut diags)
                .is_none()
        );
        assert_eq!(diags.items()[1].kind(), DiagnosticKind::UnresolvedReference);
    }

    #[test]
    fn mock_and_api_data_sources_are_reported_not_read() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let mut frame = frame_of(&workspace, "list.frame.json").clone();
        frame.data = Some(crate::FrameData {
            source: "mock".into(),
            fixtures: Some("fixtures/users.json".into()),
            schema: None,
            value: None,
            endpoint: None,
        });
        let ctx = EvalContext::new(&workspace, &themes, "list.frame.json", &frame, None);
        assert_eq!(ctx.inline_data(), None);
        assert_eq!(ctx.unsupported_data_source(), Some("mock"));

        let mut diags = RenderDiagnostics::new();
        assert!(
            ctx.eval_reference(&EvalScope::new(), "@data", "root", &mut diags)
                .is_none()
        );
        assert_eq!(
            diags.items()[0].kind(),
            DiagnosticKind::UnsupportedDataSource
        );
        assert!(diags.items()[0].message().contains("only `inline` data"));
    }

    // -- state refs and aliases ------------------------------------------

    #[test]
    fn state_refs_resolve_against_declared_defaults() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let scope = EvalScope::new();

        assert_eq!(
            ctx.eval_reference(&scope, "@form.email", "root", &mut diags),
            Some(IrValue::Str("ada@example.com".into()))
        );
        assert_eq!(
            ctx.eval_reference(&scope, "@ui.open", "root", &mut diags),
            Some(IrValue::Bool(true))
        );
        assert_eq!(
            ctx.eval_reference(&scope, "@ui.count", "root", &mut diags),
            Some(IrValue::Int(3))
        );
        assert!(diags.is_empty());

        assert!(
            ctx.eval_reference(&scope, "@form.nope", "root/n", &mut diags)
                .is_none()
        );
        assert_eq!(diags.items()[0].kind(), DiagnosticKind::UnresolvedReference);
    }

    #[test]
    fn alias_refs_resolve_nested_fields_innermost_first_and_shadow_state() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();

        let mut scope = EvalScope::new();
        scope.push_alias(
            "row",
            ir(r#"{ "id": 1, "name": "Ada", "address": { "city": "Lisbon" } }"#),
        );

        assert_eq!(
            ctx.eval_reference(&scope, "@row.name", "root", &mut diags),
            Some(IrValue::Str("Ada".into()))
        );
        assert_eq!(
            ctx.eval_reference(&scope, "@row.address.city", "root", &mut diags),
            Some(IrValue::Str("Lisbon".into()))
        );

        // An alias shadows a state var with the same first segment: the
        // state default `ui.open = true` is NOT consulted inside the scope.
        let mut scope2 = EvalScope::new();
        scope2.push_alias("ui", ir(r#"{ "open": false }"#));
        assert_eq!(
            ctx.eval_reference(&scope2, "@ui.open", "root", &mut diags),
            Some(IrValue::Bool(false))
        );
        // A non-record alias binding: the bare alias resolves, a field
        // walk inside it fails with a diagnostic (no state fallback).
        let mut scope3 = EvalScope::new();
        scope3.push_alias("ui", IrValue::Str("shadowed".into()));
        assert_eq!(
            ctx.eval_reference(&scope3, "@ui", "root", &mut diags),
            Some(IrValue::Str("shadowed".into()))
        );
        assert!(
            ctx.eval_reference(&scope3, "@ui.open", "root/n", &mut diags)
                .is_none()
        );
        assert_eq!(
            diags.items().last().unwrap().kind(),
            DiagnosticKind::UnresolvedReference
        );

        // Innermost alias wins when two scopes bind the same name.
        let mut nested = scope.clone();
        nested.push_alias("row", IrValue::Str("inner".into()));
        assert_eq!(
            ctx.eval_reference(&nested, "@row", "root", &mut diags),
            Some(IrValue::Str("inner".into()))
        );

        // Unknown field inside a bound record: diagnostic.
        assert!(
            ctx.eval_reference(&scope, "@row.missing", "root/n", &mut diags)
                .is_none()
        );
        assert_eq!(
            diags.items().last().unwrap().kind(),
            DiagnosticKind::UnresolvedReference
        );
    }

    #[test]
    fn props_holes_resolve_only_inside_an_instance_scope() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();

        // Frame-level scope: no instance expansion is active, so the hole
        // is diagnosed instead of guessed.
        assert!(
            ctx.eval_reference(&EvalScope::new(), "@props.label", "root", &mut diags)
                .is_none()
        );
        assert_eq!(diags.items()[0].kind(), DiagnosticKind::MissingHoleContext);

        // Inside an instance scope the hole fills from the instance props.
        let mut props = BTreeMap::new();
        props.insert("label".to_string(), IrValue::Str("Save".into()));
        let scope = EvalScope::with_props(props);
        assert!(scope.has_props());
        assert_eq!(
            ctx.eval_reference(&scope, "@props.label", "root", &mut diags),
            Some(IrValue::Str("Save".into()))
        );
        assert!(
            ctx.eval_reference(&scope, "@props.unknown", "root/n", &mut diags)
                .is_none()
        );
        assert_eq!(
            diags.items().last().unwrap().kind(),
            DiagnosticKind::UnresolvedReference
        );
    }

    #[test]
    fn events_option_and_fn_refs_are_identified_unsupported() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let scope = EvalScope::new();

        assert!(
            ctx.eval_reference(&scope, "@events.on_press", "root", &mut diags)
                .is_none()
        );
        assert_eq!(
            diags.items()[0].kind(),
            DiagnosticKind::UnsupportedEventsHole
        );

        assert!(
            ctx.eval_reference(&scope, "@option.value", "root", &mut diags)
                .is_none()
        );
        assert_eq!(
            diags.items()[1].kind(),
            DiagnosticKind::UnsupportedOptionRef
        );

        assert!(
            ctx.eval_reference(&scope, "fn:has_error", "root", &mut diags)
                .is_none()
        );
        assert_eq!(diags.items()[2].kind(), DiagnosticKind::UnsupportedFunction);

        // Token refs pass through for the presentation layer.
        assert_eq!(
            ctx.eval_reference(&scope, "$color.surface", "root", &mut diags),
            Some(IrValue::Str("$color.surface".into()))
        );
    }

    // -- eval_ir_value / eval_prop ---------------------------------------

    #[test]
    fn eval_ir_value_recurses_into_composites_and_resolves_refs() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();
        let mut scope = EvalScope::new();
        scope.push_alias("row", ir(r#"{ "bg": "$color.canvas", "on": true }"#));

        let composite = ir(r#"{ "thumb": "@row.bg", "width": 8, "on": "@row.on" }"#);
        let evaluated = ctx
            .eval_ir_value(&scope, &composite, "root", &mut diags)
            .expect("composite evaluates");
        let IrValue::Map(map) = evaluated else {
            panic!("expected map");
        };
        // The alias ref resolved; the $ token ref passed through untouched.
        assert_eq!(map["thumb"], IrValue::Str("$color.canvas".into()));
        assert_eq!(map["width"], IrValue::Int(8));
        assert_eq!(map["on"], IrValue::Bool(true));
        assert!(diags.is_empty());

        let bad = ir(r#"{ "thumb": "@row.nope" }"#);
        assert!(
            ctx.eval_ir_value(&scope, &bad, "root/n", &mut diags)
                .is_none()
        );
        assert!(!diags.is_empty());
    }

    #[test]
    fn eval_prop_covers_value_hole_ref_and_type_mismatch() {
        let (workspace, themes) = example_project("hello_tabs_proto");
        let frame = constructed_frame();
        let ctx = constructed_ctx(&workspace, &themes, &frame);
        let mut diags = RenderDiagnostics::new();

        let prop: Prop<String> = Prop::Value("Save".into());
        assert_eq!(
            ctx.eval_prop(&EvalScope::new(), &prop, "root", &mut diags),
            Some("Save".to_string())
        );

        let mut props = BTreeMap::new();
        props.insert("count".to_string(), IrValue::Int(2));
        let scope = EvalScope::with_props(props);
        let prop: Prop<u32> = Prop::Hole("@props.count".into());
        assert_eq!(ctx.eval_prop(&scope, &prop, "root", &mut diags), Some(2));

        let prop: Prop<String> = Prop::Ref("@form.email".into());
        assert_eq!(
            ctx.eval_prop(&EvalScope::new(), &prop, "root", &mut diags),
            Some("ada@example.com".to_string())
        );

        // Resolves to the wrong shape: TypeMismatch diagnostic.
        let prop: Prop<bool> = Prop::Ref("@form.email".into());
        assert!(
            ctx.eval_prop(&EvalScope::new(), &prop, "root/n", &mut diags)
                .is_none()
        );
        assert_eq!(
            diags.items().last().unwrap().kind(),
            DiagnosticKind::TypeMismatch
        );
    }
}
