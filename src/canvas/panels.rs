//! Dock panels for the canvas workspace (wave C' of the v5 plan).
//!
//! The dock area lives in the content region below the multi-project top
//! bar: the Boards list panel in the left dock and the Canvas panel in the
//! center. The Tree (wave D') and Inspector (wave E') panels join the left
//! and right docks in their own waves. Panels delegate all content and
//! behavior to [`CanvasView`] through a weak handle, so state, gestures and
//! scroll routing stay in one place.
//!
//! Wiring follows gpui-kit 1.0.0 `gpui_base::dock`: a panel implements
//! [`BasePanel`] (behavior: name, closability, zoomability), the
//! presentation [`Panel`] (titles and menus; defaults used here, except the
//! Canvas panel hides its title bar), [`EventEmitter<PanelEvent>`],
//! [`Focusable`] and [`Render`], and is handed to the layout with
//! `DockLayout::tabs().panel(..)`.
//!
//! Wave D' adds the Tree panel below Boards in a vertical split of the left
//! dock: the declared component tree of the active board (placements and
//! their frames' node trees), built on the gpui-kit `Tree`/`TreeState`
//! components. Selection is mirrored into the per-board project state by
//! [`CanvasView::on_tree_selection_changed`] for the wave-E' inspector.

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::dock::{BasePanel, Panel, PanelEvent};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::label::Label;
use gpui_kit::component::list::ListItem;
use gpui_kit::component::tree::{Tree, TreeEntry};
use gpui_kit::component::{ColorTokens, Icon, IconName, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled as _, Subscription, TestSupportExt as _, WeakEntity,
    Window, div, px,
};
use std::collections::BTreeMap;

use super::CanvasView;
use super::tree_model::RowInfo;
use crate::values::IrValue;

/// One row of the Boards list (wave C'): the board index (passed back to
/// [`CanvasView::select_board`]), its label and whether it is the active
/// board. Pure data so the mapping is testable without a window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BoardRow {
    pub index: usize,
    pub label: String,
    pub active: bool,
}

/// Map a [`CanvasView::boards_model`] to display rows. `None` (no active
/// project) and an empty label list both yield no rows; the render path
/// shows the matching empty-state message for each case.
pub(crate) fn board_rows(model: &Option<(Vec<String>, usize)>) -> Vec<BoardRow> {
    match model {
        Some((labels, active)) => labels
            .iter()
            .enumerate()
            .map(|(index, label)| BoardRow {
                index,
                label: label.clone(),
                active: index == *active,
            })
            .collect(),
        None => Vec::new(),
    }
}

/// The Boards panel (left dock, wave C'): one row per board of the active
/// project, in workspace order. The active board is highlighted; clicking a
/// row selects that board through the production
/// [`CanvasView::select_board`], so per-board state (viewport, scroll,
/// gesture) is preserved exactly as with the removed board TabBar
/// (D4/D8). The first board is active on project open (D7) because
/// `BoardTabs` resets the active index when a project is opened.
pub struct BoardsPanel {
    focus_handle: FocusHandle,
    view: WeakEntity<CanvasView>,
}

impl BoardsPanel {
    pub fn new(view: WeakEntity<CanvasView>, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| Self {
            focus_handle: cx.focus_handle(),
            view,
        })
    }
}

impl BasePanel for BoardsPanel {
    fn panel_name(&self) -> &'static str {
        "Boards"
    }

    fn closable(&self, _cx: &App) -> bool {
        false // wave C': core panels are not user-closable
    }

    fn zoomable(&self, _cx: &App) -> bool {
        false
    }
}

impl Panel for BoardsPanel {}

impl EventEmitter<PanelEvent> for BoardsPanel {}

impl Focusable for BoardsPanel {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for BoardsPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().semantic_tokens().colors;
        let Some(view) = self.view.upgrade() else {
            return div().into_any_element();
        };
        let model = view.read(cx).boards_model();
        let Some((labels, _active)) = &model else {
            return div()
                .flex()
                .flex_col()
                .size_full()
                .p_3()
                .child(Label::new("No project selected."))
                .into_any_element();
        };
        if labels.is_empty() {
            return div()
                .flex()
                .flex_col()
                .size_full()
                .p_3()
                .child(Label::new("This project has no boards."))
                .into_any_element();
        }
        let mut list = div()
            .id("boards-list")
            .flex()
            .flex_col()
            .size_full()
            .overflow_scroll()
            .py_1();
        for row in board_rows(&model) {
            let weak = self.view.clone();
            let index = row.index;
            list = list.child(
                div()
                    .id(format!("board-row-{index}"))
                    .flex()
                    .flex_row()
                    .items_center()
                    .mx_1()
                    .px_3()
                    .py_2()
                    .rounded_md()
                    .when(row.active, |d| {
                        d.bg(colors.accent).text_color(colors.accent_foreground)
                    })
                    .when(!row.active, |d| d.text_color(colors.foreground))
                    .on_click(move |_, _, cx| {
                        if let Some(view) = weak.upgrade() {
                            view.update(cx, |view, cx| view.select_board(index, cx));
                        }
                    })
                    .child(Label::new(row.label.clone())),
            );
        }
        list.into_any_element()
    }
}

/// What the Tree panel shows for the current active state (wave D').
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TreePanelState {
    /// No project is active (home screen).
    NoProject,
    /// The active project has no boards (or no active board).
    NoBoards,
    /// The active board has no placements.
    EmptyBoard,
    /// The tree model is synced and renderable.
    Ready,
}

/// The Tree panel (left dock, below Boards in the vertical split, wave D'):
/// the declared component tree of the active board — one top-level row per
/// placement. The placement row IS the frame representation: the frame's
/// root node does not appear as a separate row; the root's declared
/// children become the placement row's direct children.
/// Built on the gpui-kit `Tree`/`TreeState` components; the retained
/// `TreeState` lives in [`CanvasView`] and is rebuilt by
/// [`CanvasView::sync_tree`] on active project/board changes. Clicking a row
/// selects it (and toggles folders, per the `Tree` contract); the selection
/// is mirrored into the per-board project state for the wave-E' inspector.
pub struct TreePanel {
    focus_handle: FocusHandle,
    view: WeakEntity<CanvasView>,
}

impl TreePanel {
    pub fn new(view: WeakEntity<CanvasView>, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| Self {
            focus_handle: cx.focus_handle(),
            view,
        })
    }
}

impl BasePanel for TreePanel {
    fn panel_name(&self) -> &'static str {
        "Tree"
    }

    fn closable(&self, _cx: &App) -> bool {
        false // wave D': core panels are not user-closable
    }

    fn zoomable(&self, _cx: &App) -> bool {
        false
    }
}

impl Panel for TreePanel {}

impl EventEmitter<PanelEvent> for TreePanel {}

impl Focusable for TreePanel {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for TreePanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().semantic_tokens().colors;
        let Some(view) = self.view.upgrade() else {
            return div().into_any_element();
        };
        let view = view.read(cx);
        match view.tree_panel_state() {
            TreePanelState::NoProject => empty_state("No project selected.", &colors),
            TreePanelState::NoBoards => empty_state("This project has no boards.", &colors),
            TreePanelState::EmptyBoard => empty_state("This board has no placements.", &colors),
            TreePanelState::Ready => {
                let rows = view.tree_rows.clone();
                let state = view.tree_state.clone();
                div()
                    .size_full()
                    .child(Tree::new(
                        &state,
                        move |ix, entry, selected, _window, _cx| {
                            tree_row_item(ix, entry, selected, &rows, colors)
                        },
                    ))
                    .into_any_element()
            }
        }
    }
}

/// Shared empty-state treatment for the dock panels (wave D').
fn empty_state(message: &'static str, colors: &ColorTokens) -> gpui_kit::AnyElement {
    div()
        .flex()
        .flex_col()
        .size_full()
        .p_3()
        .child(Label::new(message).text_color(colors.muted_foreground))
        .into_any_element()
}

/// One tree row (wave D'): indented by depth, a disclosure chevron for
/// folders (a same-width spacer for leaves keeps the alignment spine), the
/// row label, and the kind suffix. `ListItem` stacks its `children` in a
/// block container, so the chevron and label travel as ONE `h_flex` child;
/// the styled `Tree` applies the selected style itself, and colors that
/// would clash with the selected fill are only set when the row is not
/// selected.
fn tree_row_item(
    ix: usize,
    entry: &TreeEntry,
    selected: bool,
    rows: &std::collections::HashMap<String, RowInfo>,
    colors: ColorTokens,
) -> ListItem {
    let depth = entry.depth();
    let mut leading = h_flex().items_center().gap_x_1();
    if entry.is_folder() {
        let icon = if entry.is_expanded() {
            IconName::ChevronDown
        } else {
            IconName::ChevronRight
        };
        leading = leading.child(
            Icon::new(icon)
                .with_size(px(12.0))
                .when(!selected, |icon| icon.text_color(colors.muted_foreground)),
        );
    } else {
        leading = leading.child(div().w(px(12.0)).h(px(12.0)));
    }
    let row = leading.child(Label::new(entry.item().label.clone()));
    let mut item = ListItem::new(ix)
        .pl(px(4.0 + depth as f32 * 14.0))
        .pr(px(8.0))
        .child(row);
    if let Some(info) = rows.get(entry.item().id.as_str()) {
        let kind = info.kind.clone();
        item = item.suffix(move |_window, _cx| {
            Label::new(kind.clone())
                .when(!selected, |label| label.text_color(colors.muted_foreground))
                .into_any_element()
        });
    }
    item
}

/// Issue #90: the closed primitive vocabulary for the Primitives panel,
/// in display order. Matches the `PrimitiveProps` serde tag names in
/// `src/primitives.rs`.
pub(crate) const PRIMITIVE_VOCABULARY: &[&str] = &[
    "container",
    "text",
    "image",
    "button",
    "text_input",
    "select",
    "checkbox",
    "radio",
    "switch",
    "slider",
];

/// Issue #90: filter the primitive vocabulary by a case-insensitive
/// substring query. Empty query returns the full vocabulary.
pub(crate) fn filter_primitives(query: &str) -> Vec<&'static str> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return PRIMITIVE_VOCABULARY.to_vec();
    }
    PRIMITIVE_VOCABULARY
        .iter()
        .copied()
        .filter(|p| p.to_lowercase().contains(&q))
        .collect()
}

/// Issue #91: the element id of one primitive row in the Primitives
/// panel. Derived from the kind name so the row is addressable
/// deterministically (UI tests query it; the drag source carries the
/// same name). Pure and unit-testable.
pub(crate) fn primitive_row_element_id(name: &str) -> String {
    format!("primitive-row-{name}")
}

/// Issue #91: the view GPUI renders under the cursor while a primitive
/// is dragged from the Primitives panel (the in-window drag preview).
/// Deliberately non-interactive — no element id, no listeners — so it
/// inserts no hitbox and never interferes with the drop target's
/// hit-testing (gpui-0.3.0 `Div::should_insert_hitbox`).
pub(crate) struct PrimitiveDragPreview {
    name: String,
}

impl Render for PrimitiveDragPreview {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().semantic_tokens().colors;
        div()
            .flex()
            .items_center()
            .px_3()
            .py_1()
            .rounded_md()
            .bg(colors.accent.opacity(0.25))
            .text_color(colors.foreground)
            .child(Label::new(self.name.clone()))
    }
}

/// Issue #90: the Primitives panel (left dock, below Tree): lists the
/// closed primitive vocabulary with a search filter. Clicking a
/// primitive inserts it into the active board via
/// [`CanvasView::insert_primitive`].
pub struct PrimitivesPanel {
    focus_handle: FocusHandle,
    view: WeakEntity<CanvasView>,
    /// Search filter text. Owned by the panel; the InputState is created
    /// lazily on first render because it needs a Window.
    filter: String,
}

impl PrimitivesPanel {
    pub fn new(view: WeakEntity<CanvasView>, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| Self {
            focus_handle: cx.focus_handle(),
            view,
            filter: String::new(),
        })
    }
}

impl BasePanel for PrimitivesPanel {
    fn panel_name(&self) -> &'static str {
        "Primitives"
    }

    fn closable(&self, _cx: &App) -> bool {
        false
    }

    fn zoomable(&self, _cx: &App) -> bool {
        false
    }
}

impl Panel for PrimitivesPanel {}

impl EventEmitter<PanelEvent> for PrimitivesPanel {}

impl Focusable for PrimitivesPanel {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for PrimitivesPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().semantic_tokens().colors;
        let Some(view) = self.view.upgrade() else {
            return div().into_any_element();
        };
        let has_project = view.read(cx).active_project_state().is_some();
        if !has_project {
            return empty_state("No project selected.", &colors);
        }
        let primitives = filter_primitives(&self.filter);
        let mut list = div()
            .id("primitives-list")
            .flex()
            .flex_col()
            .size_full()
            .overflow_scroll()
            .py_1();
        for primitive in primitives {
            let weak = self.view.clone();
            let name = primitive.to_string();
            let name_for_click = name.clone();
            let name_for_drag = name.clone();
            let row = div()
                .id(primitive_row_element_id(&name))
                .flex()
                .flex_row()
                .items_center()
                .mx_1()
                .px_3()
                .py_2()
                .rounded_md()
                .text_color(colors.foreground)
                .hover(|d| d.bg(colors.accent.opacity(0.15)))
                .on_click(move |_, window, cx| {
                    if let Some(view) = weak.upgrade() {
                        view.update(cx, |view, cx| {
                            view.insert_primitive(name_for_click.clone(), window, cx);
                        });
                    }
                })
                // Issue #91: the row is a GPUI in-window drag source
                // carrying the primitive kind name; the canvas region is
                // the drop target (CanvasView::handle_primitive_drop). A
                // plain click never moves beyond the drag threshold, so
                // on_click above still fires; GPUI suppresses the click
                // when a drag actually starts.
                .on_drag(
                    name_for_drag,
                    |name: &String, _offset, _window, cx: &mut App| {
                        cx.new(|_| PrimitiveDragPreview { name: name.clone() })
                    },
                )
                .child(Label::new(name.clone()));
            // Register the row for UI tests (inert without the
            // `test-support` feature: a no-op passthrough).
            list = list.child(row.test_support());
        }
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(list)
            .into_any_element()
    }
}

/// Issue #89: the scalar kind of an editable inspector field — how the
/// edited text parses into an [`IrValue`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FieldKind {
    /// Free text: strings, token refs, enum members.
    Text,
    /// An integer or float literal (runtime refs still pass through).
    Number,
    /// `true` / `false` (runtime refs still pass through).
    Bool,
    /// List/record props and component props without a scalar schema
    /// entry: rendered read-only, never editable.
    ReadOnly,
}

/// Issue #89: one prop row of the inspector's node subject.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PropField {
    /// The prop name as written in the IR document.
    pub name: String,
    /// The current value, as displayed in the input or the read-only label.
    pub value: String,
    /// How an edited text parses and validates.
    pub kind: FieldKind,
}

/// Issue #89: which placement coordinate an inspector edit targets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PositionAxis {
    X,
    Y,
}

impl PositionAxis {
    /// The field key of the axis in the inspector ("x" / "y").
    pub(crate) fn field_key(self) -> &'static str {
        match self {
            PositionAxis::X => "x",
            PositionAxis::Y => "y",
        }
    }
}

/// Issue #89: an inspector edit rejected by validation (or a failed
/// persist), rendered inline under the offending field. The subject key
/// scopes the error to the selection it belongs to, so a stale error
/// never renders under another subject's same-named field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InspectorError {
    /// The subject key the error belongs to ([`InspectorSubject::key`]).
    pub subject: String,
    /// The field key within the subject ("x", "y", or a prop name).
    pub field: String,
    /// The human-readable rejection message.
    pub message: String,
}

impl InspectorError {
    /// The error of a placement-position edit.
    pub(crate) fn placement(placement_id: &str, axis: PositionAxis, message: String) -> Self {
        Self {
            subject: format!("placement/{placement_id}"),
            field: axis.field_key().to_string(),
            message,
        }
    }

    /// The error of a node-prop edit.
    pub(crate) fn node_prop(
        placement_id: &str,
        node_id: &str,
        prop: &str,
        message: String,
    ) -> Self {
        Self {
            subject: format!("node/{placement_id}/{node_id}"),
            field: prop.to_string(),
            message,
        }
    }
}

/// Issue #89: parse an inspector position edit. Whole pixels only — the
/// IR `Position` is integer px. Non-numeric input is rejected with a
/// clear message; the caller surfaces it inline and persists nothing.
pub(crate) fn parse_position_input(text: &str) -> Result<i64, String> {
    let trimmed = text.trim();
    trimmed
        .parse::<i64>()
        .map_err(|_| format!("`{trimmed}` is not a whole-pixel number"))
}

/// Issue #89: parse the edited text of one inspector field into the
/// [`IrValue`] the IR stores. The field kind drives the parse; runtime
/// references (`$...`, `@...`, `fn:...`) pass through as strings in
/// Number/Bool fields too — their type is only known at runtime, the
/// same skip [`crate::prop_schema::TypeExpr::check_value`] applies.
pub(crate) fn parse_field_input(kind: FieldKind, text: &str) -> Result<IrValue, String> {
    let trimmed = text.trim();
    match kind {
        // Strings keep the raw text: surrounding spaces can be intentional.
        FieldKind::Text => Ok(IrValue::Str(text.to_string())),
        FieldKind::Number => {
            if let Ok(int) = trimmed.parse::<i64>() {
                return Ok(IrValue::Int(int));
            }
            if let Ok(float) = trimmed.parse::<f64>() {
                return Ok(IrValue::Float(float));
            }
            if crate::values::classify_ref(trimmed).is_some() {
                return Ok(IrValue::Str(trimmed.to_string()));
            }
            Err(format!("`{trimmed}` is not a number"))
        }
        FieldKind::Bool => match trimmed.to_ascii_lowercase().as_str() {
            "true" => Ok(IrValue::Bool(true)),
            "false" => Ok(IrValue::Bool(false)),
            _ if crate::values::classify_ref(trimmed).is_some() => {
                Ok(IrValue::Str(trimmed.to_string()))
            }
            _ => Err(format!(
                "`{trimmed}` is not a boolean (expected `true` or `false`)"
            )),
        },
        FieldKind::ReadOnly => Err("prop is read-only in the inspector".to_string()),
    }
}

/// Classify a serialized primitive prop value into a field kind and its
/// display text.
fn classify_json_value(value: &serde_json::Value) -> (FieldKind, String) {
    match value {
        serde_json::Value::String(s) => (FieldKind::Text, s.clone()),
        serde_json::Value::Number(n) => (FieldKind::Number, n.to_string()),
        serde_json::Value::Bool(b) => (FieldKind::Bool, b.to_string()),
        other => (
            FieldKind::ReadOnly,
            serde_json::to_string(other).unwrap_or_default(),
        ),
    }
}

/// Classify a component-instance prop value into a field kind and its
/// display text.
fn classify_ir_value(value: &IrValue) -> (FieldKind, String) {
    match value {
        IrValue::Str(s) => (FieldKind::Text, s.clone()),
        IrValue::Int(i) => (FieldKind::Number, i.to_string()),
        IrValue::Float(f) => (FieldKind::Number, f.to_string()),
        IrValue::Bool(b) => (FieldKind::Bool, b.to_string()),
        other => (
            FieldKind::ReadOnly,
            serde_json::to_string(other).unwrap_or_default(),
        ),
    }
}

/// Issue #89: the prop rows of a node subject. Primitive nodes classify
/// each present prop by its current JSON shape (string / number / bool
/// editable; composites read-only). Component instances classify by the
/// component's `props_schema` type expression (scalars and enums
/// editable; lists, malformed expressions and undeclared props
/// read-only — editing those would fail validation anyway). Pure and
/// unit-testable.
pub(crate) fn node_prop_fields(
    node: &crate::Node,
    schema: Option<&BTreeMap<String, String>>,
) -> Vec<PropField> {
    match &node.props {
        crate::Props::Primitive(primitive) => {
            let json = serde_json::to_value(primitive).unwrap_or(serde_json::Value::Null);
            let inner = json
                .as_object()
                .and_then(|obj| obj.values().next())
                .and_then(|tag| tag.as_object());
            inner
                .map(|obj| {
                    obj.iter()
                        .map(|(name, value)| {
                            let (kind, display) = classify_json_value(value);
                            PropField {
                                name: name.clone(),
                                value: display,
                                kind,
                            }
                        })
                        .collect()
                })
                .unwrap_or_default()
        }
        crate::Props::Component(map) => map
            .iter()
            .map(|(name, value)| {
                let (_, display) = classify_ir_value(value);
                let kind = match schema.and_then(|s| s.get(name)) {
                    Some(source) => match crate::prop_schema::TypeExpr::parse(source) {
                        Ok(crate::prop_schema::TypeExpr::Scalar(kind)) => match kind {
                            crate::prop_schema::ScalarKind::String => FieldKind::Text,
                            crate::prop_schema::ScalarKind::Number => FieldKind::Number,
                            crate::prop_schema::ScalarKind::Bool => FieldKind::Bool,
                        },
                        Ok(crate::prop_schema::TypeExpr::Enum(_)) => FieldKind::Text,
                        Ok(crate::prop_schema::TypeExpr::List(_)) | Err(_) => FieldKind::ReadOnly,
                    },
                    None => FieldKind::ReadOnly,
                };
                PropField {
                    name: name.clone(),
                    value: display,
                    kind,
                }
            })
            .collect(),
    }
}

/// Issue #89: validate and apply one edited prop to a primitive node's
/// tagged props. The edited document round-trips through the typed
/// [`crate::primitives::PrimitiveProps`] serde contract —
/// `deny_unknown_fields` and the per-primitive field types reject
/// unknown props, wrong value kinds and out-of-vocabulary enum members
/// — so the inspector enforces exactly the parse-time contract. Returns
/// the new props on success, the contract's error message on failure.
pub(crate) fn apply_primitive_prop_edit(
    props: &crate::Props,
    name: &str,
    value: &IrValue,
) -> Result<crate::Props, String> {
    use serde::Deserialize as _;
    let crate::Props::Primitive(primitive) = props else {
        return Err("primitive node props must be the tagged typed shape".to_string());
    };
    let mut json = serde_json::to_value(primitive).map_err(|e| e.to_string())?;
    let inner = json
        .as_object_mut()
        .and_then(|obj| obj.values_mut().next())
        .and_then(|tag| tag.as_object_mut())
        .ok_or_else(|| "primitive props must be a single-key tagged object".to_string())?;
    let encoded = serde_json::to_value(value).map_err(|e| e.to_string())?;
    inner.insert(name.to_string(), encoded);
    let parsed = crate::primitives::PrimitiveProps::deserialize(&json)
        .map_err(|e| format!("invalid value for prop `{name}`: {e}"))?;
    Ok(crate::Props::Primitive(parsed))
}

/// Issue #89: validate one edited component-instance prop against the
/// component's `props_schema`, mirroring the loader's instance check in
/// [`crate::validate`] (`TypeExpr::parse` + `check_value`; runtime refs
/// skip the check inside `check_value`).
pub(crate) fn check_component_prop(
    schema: &BTreeMap<String, String>,
    component: &str,
    name: &str,
    value: &IrValue,
) -> Result<(), String> {
    let Some(source) = schema.get(name) else {
        return Err(format!(
            "prop `{name}` is not declared in the props_schema of `{component}`"
        ));
    };
    let expr = crate::prop_schema::TypeExpr::parse(source)
        .map_err(|e| format!("prop `{name}` of `{component}`: malformed type expression: {e}"))?;
    expr.check_value(value).map_err(|message| {
        format!(
            "prop `{name}` of `{component}`: {message} (expected {})",
            expr.describe()
        )
    })
}

/// Issue #88: pure model of the inspector's current subject. Extracted
/// from the canvas selection so the panel render is a pure mapping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum InspectorSubject {
    /// No selection.
    None,
    /// A placement is selected: shows its id, frame ref and position.
    Placement {
        id: String,
        frame: String,
        x: i64,
        y: i64,
    },
    /// A node inside a placement is selected: identity labels plus the
    /// prop rows (issue #89).
    Node {
        placement: String,
        node: String,
        kind: String,
        props: Vec<PropField>,
    },
}

impl InspectorSubject {
    /// Stable key of the subject — namespaces the panel's retained input
    /// states and the inline error to the selection they belong to.
    pub(crate) fn key(&self) -> String {
        match self {
            InspectorSubject::None => String::new(),
            InspectorSubject::Placement { id, .. } => format!("placement/{id}"),
            InspectorSubject::Node {
                placement, node, ..
            } => {
                format!("node/{placement}/{node}")
            }
        }
    }
}

/// Issue #88: build the inspector subject from the active board's
/// selection and workspace. Pure and unit-testable.
pub(crate) fn inspector_subject(
    selection: Option<&super::tree_model::SelectionId>,
    workspace: &crate::Workspace,
    board: &crate::Board,
) -> InspectorSubject {
    use super::tree_model::SelectionId;
    match selection {
        None => InspectorSubject::None,
        Some(SelectionId::Placement(id)) => {
            let placement = board.frames.iter().find(|p| &p.id == id);
            match placement {
                Some(p) => InspectorSubject::Placement {
                    id: p.id.clone(),
                    frame: p.frame.clone(),
                    x: p.position.x,
                    y: p.position.y,
                },
                None => InspectorSubject::None,
            }
        }
        Some(SelectionId::Node { placement, node }) => {
            // Find the node by walking the placement's frame tree.
            // Frames are keyed by file path (the same string
            // `placement.frame` carries), not by the frame's meta id.
            let frame = workspace
                .frames
                .iter()
                .find(|(path, _)| {
                    board
                        .frames
                        .iter()
                        .any(|p| &p.id == placement && &p.frame == path)
                })
                .map(|(_, f)| f);
            let found = frame.and_then(|f| find_node(&f.root, node).map(|n| (f, n)));
            let (kind, props) = match found {
                Some((frame, found_node)) => (
                    found_node.kind.clone(),
                    node_prop_fields(
                        found_node,
                        component_schema(frame, workspace, &found_node.kind),
                    ),
                ),
                None => (String::new(), Vec::new()),
            };
            InspectorSubject::Node {
                placement: placement.clone(),
                node: node.clone(),
                kind,
                props,
            }
        }
    }
}

/// Issue #88/#89: find a node by id in a frame tree.
pub(crate) fn find_node<'a>(node: &'a crate::Node, id: &str) -> Option<&'a crate::Node> {
    if node.id == id {
        return Some(node);
    }
    node.children.iter().find_map(|child| find_node(child, id))
}

/// Issue #89: the `props_schema` of a component instance's component,
/// resolved in the IR order (frame-local > project registries). Returns
/// `None` for primitive kinds and unresolvable components.
pub(crate) fn component_schema<'a>(
    frame: &'a crate::Frame,
    workspace: &'a crate::Workspace,
    kind: &str,
) -> Option<&'a BTreeMap<String, String>> {
    if crate::NodeType::try_from(kind).is_ok() {
        return None;
    }
    frame
        .components
        .get(kind)
        .map(|c| &c.props_schema)
        .or_else(|| {
            workspace
                .registries
                .iter()
                .find_map(|(_, registry)| registry.components.get(kind).map(|c| &c.props_schema))
        })
}

/// Issue #88/#89: the Inspector panel (right dock): shows the selected
/// placement or node's properties. Placement position and scalar node
/// props are editable; edits validate and persist via
/// [`CanvasView::update_placement_position`] and
/// [`CanvasView::update_node_prop`], and rejections render as an inline
/// error under the offending field.
pub struct InspectorPanel {
    focus_handle: FocusHandle,
    view: WeakEntity<CanvasView>,
    _view_subscription: Subscription,
    /// Retained input states keyed by `<subject key>/<field key>`,
    /// created lazily on first render (an `InputState` needs a Window)
    /// and pruned when the subject changes, so a selection switch never
    /// shows another subject's draft text. Each entry's subscription
    /// submits the edited text on Enter.
    inputs: std::collections::HashMap<String, InspectorInput>,
}

/// One retained inspector input: the state entity plus the subscription
/// that submits the edited text on Enter.
struct InspectorInput {
    state: Entity<InputState>,
    _subscription: Subscription,
}

impl InspectorPanel {
    pub fn new(view: WeakEntity<CanvasView>, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            let observed = view
                .upgrade()
                .expect("CanvasView must be alive when InspectorPanel is created");
            let view_subscription = cx.observe(&observed, |_panel, _view, cx| cx.notify());
            Self {
                focus_handle: cx.focus_handle(),
                view,
                _view_subscription: view_subscription,
                inputs: std::collections::HashMap::new(),
            }
        })
    }

    /// The retained input for one editable field, creating it (and its
    /// Enter-to-submit subscription) on first render. `on_submit`
    /// receives the weak canvas view, the edited text and the app
    /// context; it routes the edit to the production view method.
    fn field_input(
        &mut self,
        key: String,
        initial: String,
        on_submit: impl Fn(&WeakEntity<CanvasView>, String, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<InputState> {
        if let Some(entry) = self.inputs.get(&key) {
            return entry.state.clone();
        }
        let state = cx.new(|cx| {
            let mut state = InputState::new(window, cx);
            // set_value emits no Change event, so seeding the input cannot
            // feed back into the submit path.
            state.set_value(initial, window, cx);
            state
        });
        let view = self.view.clone();
        let subscription = cx.subscribe(&state, move |_panel, state, event, cx| {
            if !matches!(event, InputEvent::PressEnter { .. }) {
                return;
            }
            let text = state.read(cx).value().to_string();
            on_submit(&view, text, cx);
        });
        self.inputs.insert(
            key,
            InspectorInput {
                state: state.clone(),
                _subscription: subscription,
            },
        );
        state
    }

    /// One editable field row: the field name, the input, and the inline
    /// error when the last edit of this field was rejected.
    fn editable_field_row(
        &mut self,
        subject_key: &str,
        field_key: &str,
        initial: String,
        error: Option<&InspectorError>,
        on_submit: impl Fn(&WeakEntity<CanvasView>, String, &mut App) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
        colors: &ColorTokens,
    ) -> gpui_kit::AnyElement {
        let key = format!("{subject_key}/{field_key}");
        let input = self.field_input(key, initial, on_submit, window, cx);
        let mut row = div().flex().flex_col().gap_1().child(
            h_flex()
                .items_center()
                .gap_2()
                .child(Label::new(field_key.to_string()).text_color(colors.muted_foreground))
                .child(Input::new(&input).flex_1()),
        );
        if let Some(error) = error.filter(|e| e.field == field_key) {
            row = row.child(
                Label::new(error.message.clone())
                    .text_color(colors.destructive)
                    .text_size(px(11.0)),
            );
        }
        row.into_any_element()
    }
}

impl BasePanel for InspectorPanel {
    fn panel_name(&self) -> &'static str {
        "Inspector"
    }

    fn closable(&self, _cx: &App) -> bool {
        false
    }

    fn zoomable(&self, _cx: &App) -> bool {
        false
    }
}

impl Panel for InspectorPanel {}

impl EventEmitter<PanelEvent> for InspectorPanel {}

impl Focusable for InspectorPanel {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for InspectorPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().semantic_tokens().colors;
        let Some(view) = self.view.upgrade() else {
            return div().into_any_element();
        };
        let (subject, error) = {
            let view = view.read(cx);
            (view.inspector_subject(), view.inspector_error.clone())
        };
        let subject_key = subject.key();
        // The error only renders under the subject it belongs to.
        let error = error.filter(|e| e.subject == subject_key);
        // Prune the retained inputs of fields the subject no longer shows.
        let live_keys: std::collections::HashSet<String> = match &subject {
            InspectorSubject::None => std::collections::HashSet::new(),
            InspectorSubject::Placement { .. } => [PositionAxis::X, PositionAxis::Y]
                .iter()
                .map(|axis| format!("{subject_key}/{}", axis.field_key()))
                .collect(),
            InspectorSubject::Node { props, .. } => props
                .iter()
                .filter(|field| field.kind != FieldKind::ReadOnly)
                .map(|field| format!("{subject_key}/{}", field.name))
                .collect(),
        };
        self.inputs.retain(|key, _| live_keys.contains(key));
        match subject {
            InspectorSubject::None => {
                empty_state("No selection. Click a placement on the canvas.", &colors)
            }
            InspectorSubject::Placement { id, frame, x, y } => {
                let mut content = div()
                    .id("inspector-placement-content")
                    .flex()
                    .flex_col()
                    .size_full()
                    .overflow_scroll()
                    .p_3()
                    .gap_2()
                    .child(Label::new("Placement").text_color(colors.muted_foreground))
                    .child(Label::new(format!("id: {id}")))
                    .child(Label::new(format!("frame: {frame}")))
                    .child(Label::new("Position").text_color(colors.muted_foreground));
                for (axis, value) in [(PositionAxis::X, x), (PositionAxis::Y, y)] {
                    let placement_id = id.clone();
                    content = content.child(self.editable_field_row(
                        &subject_key,
                        axis.field_key(),
                        value.to_string(),
                        error.as_ref(),
                        move |view, text, cx| {
                            let _ = view.update(cx, |view, vcx| {
                                view.update_placement_position(&placement_id, axis, text, vcx);
                            });
                        },
                        window,
                        cx,
                        &colors,
                    ));
                }
                content.child(edit_hint(&colors)).into_any_element()
            }
            InspectorSubject::Node {
                placement,
                node,
                kind,
                props,
            } => {
                let mut content = div()
                    .id("inspector-node-content")
                    .flex()
                    .flex_col()
                    .size_full()
                    .overflow_scroll()
                    .p_3()
                    .gap_2()
                    .child(Label::new("Node").text_color(colors.muted_foreground))
                    .child(Label::new(format!("id: {node}")))
                    .child(Label::new(format!("type: {kind}")))
                    .child(Label::new(format!("placement: {placement}")))
                    .child(Label::new("Props").text_color(colors.muted_foreground));
                if props.is_empty() {
                    content =
                        content.child(Label::new("No props.").text_color(colors.muted_foreground));
                }
                for field in &props {
                    if field.kind == FieldKind::ReadOnly {
                        // List/record props and undeclared component props
                        // render read-only (scope decision: scalar props are
                        // the editable minimum).
                        content = content.child(
                            h_flex()
                                .items_center()
                                .gap_2()
                                .child(Label::new(field.name.clone()))
                                .child(
                                    Label::new(field.value.clone())
                                        .text_color(colors.muted_foreground),
                                )
                                .into_any_element(),
                        );
                        continue;
                    }
                    let placement_id = placement.clone();
                    let node_id = node.clone();
                    let prop_name = field.name.clone();
                    content = content.child(self.editable_field_row(
                        &subject_key,
                        &field.name,
                        field.value.clone(),
                        error.as_ref(),
                        move |view, text, cx| {
                            let _ = view.update(cx, |view, vcx| {
                                view.update_node_prop(
                                    &placement_id,
                                    &node_id,
                                    &prop_name,
                                    text,
                                    vcx,
                                );
                            });
                        },
                        window,
                        cx,
                        &colors,
                    ));
                }
                content.child(edit_hint(&colors)).into_any_element()
            }
        }
    }
}

/// The submit hint shown below the inspector's editable fields.
fn edit_hint(colors: &ColorTokens) -> gpui_kit::AnyElement {
    Label::new("Edit a field and press Enter to apply.")
        .text_color(colors.muted_foreground)
        .text_size(px(11.0))
        .into_any_element()
}

/// The Canvas panel (center, wave C'): delegates rendering to
/// [`CanvasView::board_content`], so the entire production canvas (focus,
/// zoom, pan, scroll routing, wave-B' virtual margins) is unchanged inside
/// the dock. The panel hides its own title bar so the canvas keeps the
/// full center region.
pub struct CanvasPanel {
    focus_handle: FocusHandle,
    view: WeakEntity<CanvasView>,
    /// The dock skin caches this panel view. GPUI does not re-render a
    /// cached descendant merely because an entity it read was notified, so
    /// retain an explicit observation that invalidates the panel whenever
    /// the delegated `CanvasView` changes (zoom, pan, scroll and selection).
    _view_subscription: Subscription,
}

impl CanvasPanel {
    pub fn new(view: WeakEntity<CanvasView>, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| {
            let observed = view
                .upgrade()
                .expect("CanvasView must be alive when CanvasPanel is created");
            let view_subscription = cx.observe(&observed, |_panel, _view, cx| cx.notify());
            Self {
                focus_handle: cx.focus_handle(),
                view,
                _view_subscription: view_subscription,
            }
        })
    }
}

impl BasePanel for CanvasPanel {
    fn panel_name(&self) -> &'static str {
        "Canvas"
    }

    fn closable(&self, _cx: &App) -> bool {
        false // wave C': core panels are not user-closable
    }

    fn zoomable(&self, _cx: &App) -> bool {
        false
    }
}

impl Panel for CanvasPanel {
    fn title_bar(&self, _cx: &App) -> bool {
        false
    }
}

impl EventEmitter<PanelEvent> for CanvasPanel {}

impl Focusable for CanvasPanel {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for CanvasPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().semantic_tokens().colors;
        match self.view.upgrade() {
            // The size_full flex column constrains the delegated content
            // to the panel wrapper: without it the board scroll area would
            // grow to fit the virtual content (the wave-B' margin is one
            // viewport per side, so an unconstrained viewport feeds back
            // into an ever-growing content size).
            Some(view) => div()
                .flex()
                .flex_col()
                .size_full()
                .child(view.update(cx, |view, cx| {
                    view.board_content(window, cx, &colors).into_any_element()
                }))
                .into_any_element(),
            None => div().size_full().into_any_element(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn board_rows_mark_the_active_board_and_keep_workspace_order() {
        let model = Some((vec!["Hello".to_string(), "List".to_string()], 1));
        assert_eq!(
            board_rows(&model),
            vec![
                BoardRow {
                    index: 0,
                    label: "Hello".into(),
                    active: false,
                },
                BoardRow {
                    index: 1,
                    label: "List".into(),
                    active: true,
                },
            ]
        );
    }

    #[test]
    fn board_rows_are_empty_without_a_project_or_boards() {
        assert!(board_rows(&None).is_empty());
        assert!(board_rows(&Some((vec![], 0))).is_empty());
    }

    #[test]
    fn inspector_subject_none_without_selection() {
        let workspace = crate::Workspace::default();
        let board = crate::Board {
            schema_version: None,
            meta: crate::BoardMeta {
                id: "main".into(),
                title: None,
            },
            parent: crate::ParentRef {
                project: "app".into(),
            },
            layout: None,
            grid: None,
            frames: Vec::new(),
        };
        assert_eq!(
            inspector_subject(None, &workspace, &board),
            InspectorSubject::None
        );
    }

    #[test]
    fn inspector_subject_placement_shows_position() {
        let workspace = crate::Workspace::default();
        let board = crate::Board {
            schema_version: None,
            meta: crate::BoardMeta {
                id: "main".into(),
                title: None,
            },
            parent: crate::ParentRef {
                project: "app".into(),
            },
            layout: None,
            grid: None,
            frames: vec![crate::Placement {
                id: "p1".into(),
                frame: "f1.frame.json".into(),
                position: crate::Position { x: 10, y: 20 },
                viewport: None,
                mode: None,
                state: None,
            }],
        };
        let sel = super::super::tree_model::SelectionId::Placement("p1".into());
        assert_eq!(
            inspector_subject(Some(&sel), &workspace, &board),
            InspectorSubject::Placement {
                id: "p1".into(),
                frame: "f1.frame.json".into(),
                x: 10,
                y: 20,
            }
        );
    }

    #[test]
    fn filter_primitives_empty_query_returns_full_vocabulary() {
        let all = filter_primitives("");
        assert_eq!(all.len(), PRIMITIVE_VOCABULARY.len());
        assert!(all.contains(&"button"));
        assert!(all.contains(&"container"));
    }

    #[test]
    fn filter_primitives_substring_match_is_case_insensitive() {
        let results = filter_primitives("BUTTON");
        assert_eq!(results, vec!["button"]);
        let results = filter_primitives("text");
        assert!(results.contains(&"text"));
        assert!(results.contains(&"text_input"));
    }

    #[test]
    fn filter_primitives_no_match_returns_empty() {
        assert!(filter_primitives("xyz_nonexistent").is_empty());
    }

    /// Issue #91: the row element id is derived from the kind name, so
    /// every vocabulary primitive gets a distinct, deterministic id the
    /// drag source and UI tests can address.
    #[test]
    fn primitive_row_element_id_is_derived_from_the_kind_name() {
        assert_eq!(primitive_row_element_id("button"), "primitive-row-button");
        assert_eq!(
            primitive_row_element_id("text_input"),
            "primitive-row-text_input"
        );
        let ids: std::collections::HashSet<String> = PRIMITIVE_VOCABULARY
            .iter()
            .map(|name| primitive_row_element_id(name))
            .collect();
        assert_eq!(ids.len(), PRIMITIVE_VOCABULARY.len());
    }

    #[test]
    fn board_rows_first_board_active_on_open() {
        // D7: BoardTabs resets the active index to the first board on
        // open, so the model's active index is 0 and row 0 is active.
        let model = Some((vec!["Hello".to_string(), "List".to_string()], 0));
        let rows = board_rows(&model);
        assert!(rows[0].active);
        assert!(!rows[1].active);
    }

    // -- Issue #89: inspector validation against props_schema + write-through

    fn frame(json: &str) -> crate::Frame {
        let doc = crate::Document::from_json(json).expect("frame parses");
        let crate::Document::Frame(frame) = doc else {
            panic!("expected a Frame document");
        };
        *frame
    }

    fn board_with_placement(id: &str, frame: &str) -> crate::Board {
        crate::Board {
            schema_version: None,
            meta: crate::BoardMeta {
                id: "main".into(),
                title: None,
            },
            parent: crate::ParentRef {
                project: "app".into(),
            },
            layout: None,
            grid: None,
            frames: vec![crate::Placement {
                id: id.into(),
                frame: frame.into(),
                position: crate::Position { x: 0, y: 0 },
                viewport: None,
                mode: None,
                state: None,
            }],
        }
    }

    fn field<'a>(fields: &'a [PropField], name: &str) -> &'a PropField {
        fields
            .iter()
            .find(|f| f.name == name)
            .unwrap_or_else(|| panic!("field `{name}` not found in {fields:?}"))
    }

    #[test]
    fn parse_position_input_accepts_whole_pixels_only() {
        assert_eq!(parse_position_input("120"), Ok(120));
        assert_eq!(parse_position_input(" -45 "), Ok(-45));
        assert!(parse_position_input("abc").is_err());
        assert!(parse_position_input("").is_err());
        assert!(parse_position_input("1.5").is_err());
    }

    #[test]
    fn parse_field_input_parses_per_kind_with_ref_passthrough() {
        // Text keeps the raw text: surrounding spaces can be intentional.
        assert_eq!(
            parse_field_input(FieldKind::Text, " hi "),
            Ok(IrValue::Str(" hi ".into()))
        );
        // Number: int, float, runtime-ref passthrough, rejection.
        assert_eq!(
            parse_field_input(FieldKind::Number, "3"),
            Ok(IrValue::Int(3))
        );
        assert_eq!(
            parse_field_input(FieldKind::Number, "1.5"),
            Ok(IrValue::Float(1.5))
        );
        assert_eq!(
            parse_field_input(FieldKind::Number, "$size.4"),
            Ok(IrValue::Str("$size.4".into()))
        );
        assert!(parse_field_input(FieldKind::Number, "abc").is_err());
        // Bool: both spellings, case-insensitive, ref passthrough, rejection.
        assert_eq!(
            parse_field_input(FieldKind::Bool, "true"),
            Ok(IrValue::Bool(true))
        );
        assert_eq!(
            parse_field_input(FieldKind::Bool, "FALSE"),
            Ok(IrValue::Bool(false))
        );
        assert_eq!(
            parse_field_input(FieldKind::Bool, "@ui.open"),
            Ok(IrValue::Str("@ui.open".into()))
        );
        assert!(parse_field_input(FieldKind::Bool, "yes").is_err());
        // Read-only fields never parse.
        assert!(parse_field_input(FieldKind::ReadOnly, "x").is_err());
    }

    #[test]
    fn node_prop_fields_classify_primitive_props_by_shape() {
        let node: crate::Node = serde_json::from_str(
            r#"{
                "id": "t", "type": "text",
                "props": {"text": {"content": "Hello", "size": "$text.xl", "width": {"mode": "fill"}}}
            }"#,
        )
        .unwrap();
        let fields = node_prop_fields(&node, None);
        assert_eq!(fields.len(), 3);
        assert_eq!(field(&fields, "content").kind, FieldKind::Text);
        assert_eq!(field(&fields, "content").value, "Hello");
        assert_eq!(field(&fields, "size").kind, FieldKind::Text);
        assert_eq!(field(&fields, "size").value, "$text.xl");
        // Sizing composites are list/record-shaped: read-only.
        assert_eq!(field(&fields, "width").kind, FieldKind::ReadOnly);
        assert!(field(&fields, "width").value.contains("fill"));
    }

    #[test]
    fn node_prop_fields_classify_component_props_by_schema() {
        let node: crate::Node = serde_json::from_str(
            r#"{
                "id": "b", "type": "badge",
                "props": {"dot": false, "label": "New", "variant": "ghost", "items": [{"x": 1}], "extra": 1}
            }"#,
        )
        .unwrap();
        let schema = BTreeMap::from([
            ("dot".to_string(), "bool".to_string()),
            ("label".to_string(), "string".to_string()),
            ("variant".to_string(), "enum(primary, ghost)".to_string()),
            ("items".to_string(), "list<{ x: number }>".to_string()),
        ]);
        let fields = node_prop_fields(&node, Some(&schema));
        assert_eq!(field(&fields, "dot").kind, FieldKind::Bool);
        assert_eq!(field(&fields, "dot").value, "false");
        assert_eq!(field(&fields, "label").kind, FieldKind::Text);
        // Enums edit as text; check_value validates membership.
        assert_eq!(field(&fields, "variant").kind, FieldKind::Text);
        // List-typed props are read-only.
        assert_eq!(field(&fields, "items").kind, FieldKind::ReadOnly);
        // Undeclared props are read-only (editing would fail validation).
        assert_eq!(field(&fields, "extra").kind, FieldKind::ReadOnly);
        // A malformed expression also renders read-only.
        let malformed = BTreeMap::from([("label".to_string(), "stringy".to_string())]);
        let fields = node_prop_fields(&node, Some(&malformed));
        assert_eq!(field(&fields, "label").kind, FieldKind::ReadOnly);
    }

    #[test]
    fn apply_primitive_prop_edit_round_trips_through_the_typed_contract() {
        let props: crate::Props =
            serde_json::from_str(r#"{"text": {"content": "Hello", "size": "$text.xl"}}"#).unwrap();
        // A valid edit applies and leaves the other props untouched.
        let edited =
            apply_primitive_prop_edit(&props, "content", &IrValue::Str("Hi".into())).unwrap();
        let crate::Props::Primitive(crate::PrimitiveProps::Text(text)) = &edited else {
            panic!("expected text props, got {edited:?}");
        };
        assert_eq!(text.content, crate::Prop::Value("Hi".to_string()));
        assert_eq!(
            text.size,
            Some(crate::Prop::Value(crate::primitives::Token(
                "$text.xl".into()
            )))
        );
        // A token-contract violation is rejected: `size` must be a $ ref.
        let err =
            apply_primitive_prop_edit(&props, "size", &IrValue::Str("bogus".into())).unwrap_err();
        assert!(err.contains("token reference"), "got: {err}");
        // An unknown prop is rejected (deny_unknown_fields).
        let err =
            apply_primitive_prop_edit(&props, "bogus", &IrValue::Str("x".into())).unwrap_err();
        assert!(err.contains("unknown field"), "got: {err}");
        // An out-of-vocabulary enum member is rejected.
        let container: crate::Props =
            serde_json::from_str(r#"{"container": {"layout": "column"}}"#).unwrap();
        let err = apply_primitive_prop_edit(&container, "layout", &IrValue::Str("diagonal".into()))
            .unwrap_err();
        assert!(err.contains("unknown variant"), "got: {err}");
        // A wrong value kind is rejected.
        assert!(apply_primitive_prop_edit(&container, "layout", &IrValue::Int(3)).is_err());
        // Component maps are not primitive props.
        let map: crate::Props = serde_json::from_str(r#"{"label": "x"}"#).unwrap();
        assert!(apply_primitive_prop_edit(&map, "label", &IrValue::Str("y".into())).is_err());
    }

    #[test]
    fn check_component_prop_mirrors_the_loader_instance_check() {
        let schema = BTreeMap::from([
            ("label".to_string(), "string".to_string()),
            ("variant".to_string(), "enum(primary, ghost)".to_string()),
            ("count".to_string(), "number".to_string()),
        ]);
        // Valid values pass.
        assert!(
            check_component_prop(&schema, "btn", "label", &IrValue::Str("Save".into())).is_ok()
        );
        assert!(
            check_component_prop(&schema, "btn", "variant", &IrValue::Str("primary".into()))
                .is_ok()
        );
        assert!(check_component_prop(&schema, "btn", "count", &IrValue::Int(3)).is_ok());
        // Runtime refs skip the check (their type is known at runtime).
        assert!(
            check_component_prop(&schema, "btn", "count", &IrValue::Str("@form.count".into()))
                .is_ok()
        );
        // Enum membership is enforced.
        let err = check_component_prop(&schema, "btn", "variant", &IrValue::Str("danger".into()))
            .unwrap_err();
        assert!(
            err.contains("danger") && err.contains("primary"),
            "got: {err}"
        );
        // Wrong value kind is rejected.
        assert!(check_component_prop(&schema, "btn", "count", &IrValue::Bool(true)).is_err());
        // Undeclared props are rejected.
        let err =
            check_component_prop(&schema, "btn", "bogus", &IrValue::Str("x".into())).unwrap_err();
        assert!(err.contains("not declared"), "got: {err}");
        // Malformed type expressions are rejected.
        let malformed = BTreeMap::from([("label".to_string(), "stringy".to_string())]);
        assert!(
            check_component_prop(&malformed, "btn", "label", &IrValue::Str("x".into())).is_err()
        );
    }

    #[test]
    fn inspector_subject_node_carries_editable_prop_fields() {
        let frame = frame(
            r#"{
                "Frame": {
                    "id": "f",
                    "theme": {"name": "brand", "mode": "light"},
                    "viewport": {"preset": "mobile"},
                    "root": {"id": "root", "type": "page", "children": [
                        {"id": "t", "type": "text", "props": {"text": {"content": "Hello"}}}
                    ]}
                }
            }"#,
        );
        let mut workspace = crate::Workspace::default();
        workspace.frames.push(("f.frame.json".to_string(), frame));
        let board = board_with_placement("p1", "f.frame.json");
        let sel = super::super::tree_model::SelectionId::Node {
            placement: "p1".into(),
            node: "t".into(),
        };
        let subject = inspector_subject(Some(&sel), &workspace, &board);
        let InspectorSubject::Node { kind, props, .. } = subject else {
            panic!("expected a node subject, got {subject:?}");
        };
        assert_eq!(kind, "text");
        assert_eq!(props.len(), 1);
        assert_eq!(props[0].name, "content");
        assert_eq!(props[0].kind, FieldKind::Text);
        assert_eq!(props[0].value, "Hello");
    }

    #[test]
    fn inspector_subject_component_instance_uses_the_frame_local_schema() {
        let frame = frame(
            r#"{
                "Frame": {
                    "id": "f",
                    "theme": {"name": "brand", "mode": "light"},
                    "viewport": {"preset": "mobile"},
                    "components": {
                        "badge": {
                            "props_schema": {"dot": "bool", "label": "string"},
                            "root": {"id": "self", "type": "container"}
                        }
                    },
                    "root": {"id": "root", "type": "page", "children": [
                        {"id": "b", "type": "badge", "props": {"dot": false, "label": "New", "extra": 1}}
                    ]}
                }
            }"#,
        );
        let mut workspace = crate::Workspace::default();
        workspace.frames.push(("f.frame.json".to_string(), frame));
        let board = board_with_placement("p1", "f.frame.json");
        let sel = super::super::tree_model::SelectionId::Node {
            placement: "p1".into(),
            node: "b".into(),
        };
        let subject = inspector_subject(Some(&sel), &workspace, &board);
        let InspectorSubject::Node { kind, props, .. } = subject else {
            panic!("expected a node subject, got {subject:?}");
        };
        assert_eq!(kind, "badge");
        assert_eq!(field(&props, "dot").kind, FieldKind::Bool);
        assert_eq!(field(&props, "label").kind, FieldKind::Text);
        // Undeclared instance props render read-only.
        assert_eq!(field(&props, "extra").kind, FieldKind::ReadOnly);
    }

    #[test]
    fn component_schema_resolves_frame_local_then_registries_and_skips_primitives() {
        let frame = frame(
            r#"{
                "Frame": {
                    "id": "f",
                    "theme": {"name": "brand", "mode": "light"},
                    "viewport": {"preset": "mobile"},
                    "components": {
                        "local_badge": {
                            "props_schema": {"label": "string"},
                            "root": {"id": "self", "type": "container"}
                        }
                    },
                    "root": {"id": "root", "type": "page"}
                }
            }"#,
        );
        let mut workspace = crate::Workspace::default();
        // Primitive kinds never resolve to a schema.
        assert!(component_schema(&frame, &workspace, "text").is_none());
        // Frame-local components resolve.
        assert_eq!(
            component_schema(&frame, &workspace, "local_badge")
                .and_then(|s| s.get("label"))
                .map(String::as_str),
            Some("string")
        );
        // Project registries resolve when the frame does not declare the component.
        let registry: crate::ComponentRegistry = serde_json::from_str(
            r#"{"components": {"proj_badge": {"props_schema": {"count": "number"}, "root": {"id": "self", "type": "container"}}}}"#,
        )
        .unwrap();
        workspace
            .registries
            .push(("components/registry.json".to_string(), registry));
        assert_eq!(
            component_schema(&frame, &workspace, "proj_badge")
                .and_then(|s| s.get("count"))
                .map(String::as_str),
            Some("number")
        );
        // Unknown kinds resolve to nothing.
        assert!(component_schema(&frame, &workspace, "nope").is_none());
    }

    #[test]
    fn inspector_subject_key_and_error_scope_to_the_subject() {
        let placement = InspectorSubject::Placement {
            id: "p1".into(),
            frame: "f.frame.json".into(),
            x: 0,
            y: 0,
        };
        assert_eq!(placement.key(), "placement/p1");
        let node = InspectorSubject::Node {
            placement: "p1".into(),
            node: "n1".into(),
            kind: "text".into(),
            props: Vec::new(),
        };
        assert_eq!(node.key(), "node/p1/n1");
        assert_eq!(InspectorSubject::None.key(), "");
        // The error constructors carry the same subject keys.
        let error = InspectorError::placement("p1", PositionAxis::X, "bad".into());
        assert_eq!(error.subject, placement.key());
        assert_eq!(error.field, "x");
        let error = InspectorError::node_prop("p1", "n1", "content", "bad".into());
        assert_eq!(error.subject, node.key());
        assert_eq!(error.field, "content");
    }
}
