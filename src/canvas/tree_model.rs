//! Pure component-tree model for the wave-D' Tree panel.
//!
//! The tree shows the ACTIVE board's declared hierarchy: one top-level row
//! per placement. The placement row IS the frame representation — the
//! frame's root node does not appear as a separate row; the root's
//! declared children become the placement row's direct children.
//! The model is pure data (no GPUI types) so it is unit-testable without a
//! window; [`super::CanvasView::sync_tree`] maps it onto the gpui-kit
//! `TreeState` items.
//!
//! Boundaries (declared tree only): `repeat` instances, component-instance
//! internals (an instance's body lives in the component definition, not in
//! the frame document) and resolved/computed values are not rows. The
//! wave-E' inspector consumes [`SelectionId`] to show declared and computed
//! attributes of the selected row.

use std::collections::{HashMap, HashSet};

use crate::{Board, Node, Workspace};

/// Stable identity of a selected component-tree row (wave D').
///
/// Domain-derived, so it survives re-renders and board switches: placement
/// ids are unique within a board, and node ids are unique within a frame
/// document (IR contract). A node row also names the placement that
/// instantiates its frame, because the same frame can be placed several
/// times on one board.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum SelectionId {
    /// A placement row of the active board.
    Placement(String),
    /// A node row: the placement plus the node id within its frame.
    Node { placement: String, node: String },
}

impl SelectionId {
    /// Stable tree item id for this selection. Ids are escaped so arbitrary
    /// user strings cannot collide across rows or with the separator.
    pub(crate) fn item_id(&self) -> String {
        match self {
            SelectionId::Placement(placement) => format!("p/{}", escape(placement)),
            SelectionId::Node { placement, node } => {
                format!("n/{}/{}", escape(placement), escape(node))
            }
        }
    }
}

/// Escape the item-id separator and the escape character itself.
fn escape(id: &str) -> String {
    id.replace('%', "%25").replace('/', "%2F")
}

/// What the tree panel knows about one row, keyed by item id: the selection
/// the row maps to (read back when the gpui-kit tree's internal selection
/// changes) and the kind suffix shown next to the label.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RowInfo {
    pub selection: SelectionId,
    /// Kind suffix: the frame ref for placements, the node type for nodes.
    pub kind: String,
}

/// One row of the component tree model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TreeRow {
    /// Stable tree item id (see [`SelectionId::item_id`]).
    pub item_id: String,
    /// Display label: the placement id or the node id.
    pub label: String,
    /// Kind suffix shown next to the label.
    pub kind: String,
    /// Depth in the tree (0 = placement row).
    pub depth: usize,
    /// The selection this row maps to.
    pub selection: SelectionId,
    /// Child rows (empty for leaves).
    pub children: Vec<TreeRow>,
}

/// Per-board tree state (wave D'): expansion and selection, stored per board
/// path in the project state so switching boards preserves both. Expansion is
/// keyed by tree item id; the selection by [`SelectionId`].
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct BoardTreeState {
    /// Item ids of expanded rows.
    pub expanded: HashSet<String>,
    /// The selected row, if any. Read by the wave-E' inspector.
    pub selection: Option<SelectionId>,
}

/// Build the component tree model of `board`: one top-level row per
/// placement, in board order. The placement row IS the frame
/// representation — the frame's root node does not appear as a separate
/// row; the root's declared children become the placement row's direct
/// children. A placement whose frame ref does not resolve yields a leaf
/// row (the canvas renders the same unresolved placement with its
/// editor-owned fallback; the tree never panics on dangling refs).
pub(crate) fn board_tree(workspace: &Workspace, board: &Board) -> Vec<TreeRow> {
    board
        .frames
        .iter()
        .map(|placement| {
            let selection = SelectionId::Placement(placement.id.clone());
            let frame = workspace
                .frames
                .iter()
                .find(|(path, _)| path == &placement.frame)
                .map(|(_, frame)| frame);
            // The placement row IS the frame representation: the frame's
            // root node does not appear as a separate row. The root's
            // declared children become the placement row's direct children.
            let children = match frame {
                Some(frame) => frame
                    .root
                    .children
                    .iter()
                    .map(|child| node_row(&placement.id, child, 1))
                    .collect(),
                None => Vec::new(),
            };
            TreeRow {
                item_id: selection.item_id(),
                label: placement.id.clone(),
                kind: placement.frame.clone(),
                depth: 0,
                selection,
                children,
            }
        })
        .collect()
}

/// One node row and its declared descendants, at `depth` (1 = direct
/// child of the frame root under its placement row).
fn node_row(placement_id: &str, node: &Node, depth: usize) -> TreeRow {
    let selection = SelectionId::Node {
        placement: placement_id.to_string(),
        node: node.id.clone(),
    };
    TreeRow {
        item_id: selection.item_id(),
        label: node.id.clone(),
        kind: node.kind.clone(),
        depth,
        selection,
        children: node
            .children
            .iter()
            .map(|child| node_row(placement_id, child, depth + 1))
            .collect(),
    }
}

/// Flatten the model into the item-id keyed map the panel and the selection
/// sync read.
pub(crate) fn row_info_map(rows: &[TreeRow]) -> HashMap<String, RowInfo> {
    fn walk(rows: &[TreeRow], map: &mut HashMap<String, RowInfo>) {
        for row in rows {
            map.insert(
                row.item_id.clone(),
                RowInfo {
                    selection: row.selection.clone(),
                    kind: row.kind.clone(),
                },
            );
            walk(&row.children, map);
        }
    }
    let mut map = HashMap::new();
    walk(rows, &mut map);
    map
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::load_project;
    use std::path::Path;

    fn example_workspace(name: &str) -> Workspace {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("examples")
            .join(name);
        load_project(&dir).expect("load example project")
    }

    fn board_of<'a>(workspace: &'a Workspace, path: &str) -> &'a Board {
        &workspace
            .boards
            .iter()
            .find(|(p, _)| p == path)
            .unwrap_or_else(|| panic!("board {path} not found"))
            .1
    }

    #[test]
    fn hello_board_tree_has_one_row_per_placement_in_board_order() {
        let workspace = example_workspace("hello_tabs_proto");
        let board = board_of(&workspace, "hello.board.json");
        let rows = board_tree(&workspace, board);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].label, "hello-mobile");
        assert_eq!(rows[1].label, "hello-watch");
        assert_eq!(rows[0].depth, 0);
        assert_eq!(rows[0].kind, "hello.frame.json");
        assert_eq!(
            rows[0].selection,
            SelectionId::Placement("hello-mobile".into())
        );
    }

    #[test]
    fn placement_rows_expand_into_the_frame_declared_node_tree() {
        let workspace = example_workspace("hello_tabs_proto");
        let board = board_of(&workspace, "hello.board.json");
        let rows = board_tree(&workspace, board);
        // The frame root does NOT appear as a row: the placement row IS
        // the frame. The root's children are the placement row's direct
        // children at depth 1.
        let content = rows[0]
            .children
            .iter()
            .find(|row| row.label == "content")
            .expect("content row");
        assert_eq!(content.depth, 1);
        assert_eq!(
            content.selection,
            SelectionId::Node {
                placement: "hello-mobile".into(),
                node: "content".into(),
            }
        );
        // Declared descendants nest with increasing depth.
        assert_eq!(content.children[0].label, "hello-text");
        assert_eq!(content.children[0].depth, 2);
        assert_eq!(content.children[0].kind, "text");
        // Leaves have no children.
        assert!(content.children[0].children.is_empty());
    }

    #[test]
    fn same_frame_placed_twice_yields_distinct_namespaced_item_ids() {
        let workspace = example_workspace("hello_tabs_proto");
        let board = board_of(&workspace, "hello.board.json");
        let rows = board_tree(&workspace, board);
        // Both placements reference hello.frame.json; node rows must not
        // collide across placements. The first child of each placement
        // row is the root's first child ("content").
        let mobile_content = rows[0].children[0].item_id.clone();
        let watch_content = rows[1].children[0].item_id.clone();
        assert_ne!(mobile_content, watch_content);
        let map = row_info_map(&rows);
        assert_eq!(map.len(), total_rows(&rows));
        assert_eq!(
            map[&mobile_content].selection,
            SelectionId::Node {
                placement: "hello-mobile".into(),
                node: "content".into(),
            }
        );
        assert_eq!(
            map[&watch_content].selection,
            SelectionId::Node {
                placement: "hello-watch".into(),
                node: "content".into(),
            }
        );
    }

    /// Total rows in the model: every placement plus every declared node.
    fn total_rows(rows: &[TreeRow]) -> usize {
        rows.iter().map(|row| 1 + total_rows(&row.children)).sum()
    }

    #[test]
    fn item_ids_escape_separator_and_escape_characters() {
        assert_eq!(SelectionId::Placement("a/b".into()).item_id(), "p/a%2Fb");
        assert_eq!(
            SelectionId::Node {
                placement: "p%1".into(),
                node: "n/1".into(),
            }
            .item_id(),
            "n/p%251/n%2F1"
        );
        // Escaping is injective for the separator: distinct ids stay distinct.
        assert_ne!(
            SelectionId::Placement("a/b".into()).item_id(),
            SelectionId::Placement("a%2Fb".into()).item_id()
        );
    }

    #[test]
    fn dangling_frame_ref_yields_a_leaf_placement_row() {
        let workspace = example_workspace("hello_tabs_proto");
        let board = board_of(&workspace, "hello.board.json");
        let mut dangling = board.clone();
        dangling.frames[0].frame = "frames/missing.frame.json".into();
        let rows = board_tree(&workspace, &dangling);
        assert_eq!(rows[0].label, "hello-mobile");
        assert!(rows[0].children.is_empty());
        assert_eq!(rows[0].kind, "frames/missing.frame.json");
        // The other placement still resolves.
        assert!(!rows[1].children.is_empty());
    }

    #[test]
    fn board_without_placements_yields_no_rows() {
        let workspace = example_workspace("hello_tabs_proto");
        let board = board_of(&workspace, "hello.board.json");
        let mut empty = board.clone();
        empty.frames.clear();
        assert!(board_tree(&workspace, &empty).is_empty());
    }

    #[test]
    fn row_info_map_covers_every_row_exactly_once() {
        let workspace = example_workspace("hello_tabs_proto");
        let board = board_of(&workspace, "list.board.json");
        let rows = board_tree(&workspace, board);
        let map = row_info_map(&rows);
        assert_eq!(map.len(), total_rows(&rows));
        for row in &rows {
            assert_eq!(map[&row.item_id].kind, row.kind);
        }
    }

    #[test]
    fn board_tree_state_defaults_to_no_expansion_and_no_selection() {
        let state = BoardTreeState::default();
        assert!(state.expanded.is_empty());
        assert_eq!(state.selection, None);
    }
}
