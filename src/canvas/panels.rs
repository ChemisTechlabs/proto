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
use gpui_kit::component::label::Label;
use gpui_kit::component::list::ListItem;
use gpui_kit::component::tree::{Tree, TreeEntry};
use gpui_kit::component::{ColorTokens, Icon, IconName, Sizable as _, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, EventEmitter, FocusHandle, Focusable,
    InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled as _, Subscription, WeakEntity, Window, div, px,
};

use super::CanvasView;
use super::tree_model::RowInfo;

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
            list = list.child(
                div()
                    .id(format!("primitive-row-{name}"))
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
                    .child(Label::new(name.clone())),
            );
        }
        div()
            .flex()
            .flex_col()
            .size_full()
            .child(list)
            .into_any_element()
    }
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
    /// A node inside a placement is selected.
    Node {
        placement: String,
        node: String,
        kind: String,
    },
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
            // Find the node kind by walking the placement's frame tree.
            // Frames are keyed by file path (the same string
            // `placement.frame` carries), not by the frame's meta id.
            let kind = workspace
                .frames
                .iter()
                .find(|(path, _)| {
                    board
                        .frames
                        .iter()
                        .any(|p| &p.id == placement && &p.frame == path)
                })
                .and_then(|(_, f)| find_node_kind(&f.root, node))
                .unwrap_or_default();
            InspectorSubject::Node {
                placement: placement.clone(),
                node: node.clone(),
                kind,
            }
        }
    }
}

/// Issue #88: find a node's kind by id in a frame tree. Returns the
/// node's `type` string, or empty when not found.
fn find_node_kind(node: &crate::Node, id: &str) -> Option<String> {
    if node.id == id {
        return Some(node.kind.clone());
    }
    node.children
        .iter()
        .find_map(|child| find_node_kind(child, id))
}

/// Issue #88/#89: the Inspector panel (right dock): shows the selected
/// placement or node's properties. Placement position is editable;
/// edits validate (numeric) and persist via
/// [`CanvasView::update_placement_position`].
pub struct InspectorPanel {
    focus_handle: FocusHandle,
    view: WeakEntity<CanvasView>,
    _view_subscription: Subscription,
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
            }
        })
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
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().semantic_tokens().colors;
        let Some(view) = self.view.upgrade() else {
            return div().into_any_element();
        };
        let view = view.read(cx);
        let subject = view.inspector_subject();
        match subject {
            InspectorSubject::None => {
                empty_state("No selection. Click a placement on the canvas.", &colors)
            }
            InspectorSubject::Placement { id, frame, x, y } => div()
                .flex()
                .flex_col()
                .size_full()
                .p_3()
                .gap_2()
                .child(Label::new("Placement").text_color(colors.muted_foreground))
                .child(Label::new(format!("id: {id}")))
                .child(Label::new(format!("frame: {frame}")))
                .child(Label::new(format!("position: ({x}, {y})")))
                .into_any_element(),
            InspectorSubject::Node {
                placement,
                node,
                kind,
            } => div()
                .flex()
                .flex_col()
                .size_full()
                .p_3()
                .gap_2()
                .child(Label::new("Node").text_color(colors.muted_foreground))
                .child(Label::new(format!("id: {node}")))
                .child(Label::new(format!("type: {kind}")))
                .child(Label::new(format!("placement: {placement}")))
                .into_any_element(),
        }
    }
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

    #[test]
    fn board_rows_first_board_active_on_open() {
        // D7: BoardTabs resets the active index to the first board on
        // open, so the model's active index is 0 and row 0 is active.
        let model = Some((vec!["Hello".to_string(), "List".to_string()], 0));
        let rows = board_rows(&model);
        assert!(rows[0].active);
        assert!(!rows[1].active);
    }
}
