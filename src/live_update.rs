//! Live-update brain for the canvas (Phase 3b-2, ChemisTechlabs/proto#5).
//!
//! This module is the pure half of the maintainer requirement "Data should
//! be observed directly from surrealdb in live queries. After any change,
//! repaint specific canvas component.": it resolves which in-memory state a
//! live-query [`Change`] affects, invalidates exactly the affected render
//! cache entries, and applies re-read documents to the open project's
//! [`Workspace`]. It is deliberately free of GPUI types and of the store
//! itself, so every rule here is unit-testable without a window and runs in
//! the default `cargo test` suite; the canvas (`src/canvas/live_bridge.rs`)
//! wires it to GPUI and the store, and `cx.notify()` happens only there.
//!
//! ## Record ids vs. workspace keys
//!
//! Live events carry record ids in their SQL string form (`frame:…`); the
//! in-memory [`Workspace`] is keyed by flatten-convention file names
//! (`<name>.frame.json`). [`RecordIndex`] is the bidirectional mapping
//! between the two, built once when a project opens from the store
//! ([`crate::storage::crud::Store::record_index`]) and maintained by
//! [`apply_change`] as events arrive. All index keys are the `to_sql()`
//! form, exactly the form [`Change::record_id`] carries.
//!
//! ## Two-phase update
//!
//! 1. [`plan_change`] (pure read): decide whether the event belongs to the
//!    open project at all and which records the bridge must re-read from
//!    the store ([`Reread`]). Create events carry an unknown record id, so
//!    the bridge resolves their owning project and `name` field first
//!    ([`CreateInfo`], via
//!    [`crate::storage::crud::Store::record_owner`]); Update/Delete events
//!    are routed by index membership alone.
//! 2. [`apply_change`] (pure mutation): given the re-read documents
//!    ([`Fetched`]), update the workspace, the index and the render cache,
//!    and report what must repaint ([`Outcome`]). A fetched `None` means
//!    the record is gone and applies as a delete.
//!
//! ## Affected-set rules
//!
//! - frame event → re-read the frame plus its incoming `places` edges
//!   ([`crate::storage::crud::Store::list_placements_for_frame`]);
//!   invalidate exactly those placements' geometry and the frame's render
//!   plan; repaint the boards placing it.
//! - `places` edge event → that placement only.
//! - theme event → the placements whose *effective* theme ref (frame theme
//!   name + placement mode override) matches; invalidate their frames'
//!   render plans (geometry does not depend on themes); repaint their
//!   boards.
//! - board event → that board's tab content; its placements are re-read
//!   wholesale and its edge mappings resynced from `list_places`.
//! - project event → the project document and the chrome (tab bar);
//!   conservatively invalidates every render plan (project defaults feed
//!   evaluation).
//! - component event → every render plan and every board (component content
//!   resolves into any frame through the project registry); geometry
//!   untouched.
//! - Delete actions → remove the affected state. A frame delete also
//!   removes its placements; the engine's edge cascade arrives as later
//!   edge Delete events, which then no-op on the removed index entries.
//! - `design_system`/`asset` events (not rendered by the canvas today) and
//!   events for records outside the open project → unrelated: nothing is
//!   invalidated.
//!
//! ## Cache keying
//!
//! [`RenderCache`] keys geometry by places-edge record id and render-plan
//! validity by frame record id; a plan entry records the placement edge it
//! was built for, because two placements of one frame with different
//! overrides plan differently — a lookup for another edge misses and
//! recomputes. The canvas is read-only, so every mutation arrives as a live
//! event and invalidation-on-event is complete; a lagging receiver
//! (`RecvError::Lagged`) triggers a full project reload in the bridge
//! instead of event-level repair.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value as Json;
use surrealdb::types::{RecordId, ToSql};

use crate::component::{Component, ComponentRegistry};
use crate::document::{Board, Frame, Placement, Project};
use crate::storage::crud::{
    EXPORTED_COMPONENTS_DIR, EXPORTED_REGISTRY_FILE, PlacementEdge, PlacementEdgeRecord,
    ProjectRecords,
};
use crate::storage::live::{Change, ChangeAction};
use crate::storage::mapping::{
    board_file_name, frame_file_name, placement_from_edge, theme_file_name,
};
use crate::storage::{StorageError, Store};
use crate::theme::Theme;
use crate::validate::Workspace;

// ---------------------------------------------------------------------------
// Record index
// ---------------------------------------------------------------------------

/// Where one `places` edge lives in the in-memory workspace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EdgeLocation {
    /// The board's workspace key (`<name>.board.json`).
    pub board_key: String,
    /// The placement short id (the edge `name` field = `Placement.id`).
    pub placement_id: String,
    /// The frame endpoint record id (SQL string form).
    pub frame_rid: String,
}

/// Bidirectional mapping between store record ids (SQL string form) and
/// in-memory workspace keys for one open project (Phase 3b-2).
///
/// Built at open from [`ProjectRecords`] and maintained by [`apply_change`];
/// the render path and the affected-set resolution read it, never the
/// store, so both stay pure.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RecordIndex {
    /// The project record id (SQL string form).
    pub project: String,
    /// The project short name (the key the name-based store getters take).
    pub project_name: String,
    /// Frame record id -> workspace key.
    frames: BTreeMap<String, String>,
    /// Workspace key -> frame record id.
    frame_rids: BTreeMap<String, String>,
    /// Board record id -> workspace key.
    boards: BTreeMap<String, String>,
    /// Workspace key -> board record id.
    board_rids: BTreeMap<String, String>,
    /// Theme record id -> (name, mode).
    themes: BTreeMap<String, (String, String)>,
    /// Places edge record id -> location.
    edges: BTreeMap<String, EdgeLocation>,
    /// (board key, placement id) -> places edge record id.
    edge_rids: BTreeMap<(String, String), String>,
    /// Component record id -> registry map key (the `name` field).
    components: BTreeMap<String, String>,
}

impl RecordIndex {
    /// Build the index of a freshly opened project from its store rows.
    /// Placements whose board is not part of the project are skipped
    /// defensively (the store getter only returns the project's own).
    pub fn from_records(records: &ProjectRecords) -> Self {
        let mut index = Self {
            project: records.project.to_sql(),
            project_name: records.project_name.clone(),
            ..Self::default()
        };
        for (rid, name) in &records.boards {
            index.register_board(rid.clone(), board_file_name(name));
        }
        for (rid, name) in &records.frames {
            index.register_frame(rid.clone(), frame_file_name(name));
        }
        for (rid, name, mode) in &records.themes {
            index.register_theme(rid.clone(), name.clone(), mode.clone());
        }
        for (rid, name) in &records.components {
            index.register_component(rid.clone(), name.clone());
        }
        for edge in &records.placements {
            let board_rid = edge.board.to_sql();
            let Some(board_key) = index.board_key(&board_rid).map(str::to_owned) else {
                continue;
            };
            let Some(placement_id) = edge.edge.get("name").and_then(Json::as_str) else {
                continue;
            };
            index.register_edge(
                edge.id.to_sql(),
                EdgeLocation {
                    board_key,
                    placement_id: placement_id.to_string(),
                    frame_rid: edge.frame.to_sql(),
                },
            );
        }
        index
    }

    /// Whether the index tracks `rid` on `table` — the routing filter that
    /// makes events of other projects (and untracked tables) no-ops.
    pub fn knows_record(&self, table: &str, rid: &str) -> bool {
        match table {
            "frame" => self.frames.contains_key(rid),
            "board" => self.boards.contains_key(rid),
            "theme" => self.themes.contains_key(rid),
            "places" => self.edges.contains_key(rid),
            "project" => self.project == rid,
            "component" => self.components.contains_key(rid),
            _ => false,
        }
    }

    /// The workspace key of a frame record id.
    pub fn frame_key(&self, rid: &str) -> Option<&str> {
        self.frames.get(rid).map(String::as_str)
    }

    /// The record id of a frame workspace key.
    pub fn frame_rid(&self, key: &str) -> Option<&str> {
        self.frame_rids.get(key).map(String::as_str)
    }

    /// The workspace key of a board record id.
    pub fn board_key(&self, rid: &str) -> Option<&str> {
        self.boards.get(rid).map(String::as_str)
    }

    /// The record id of a board workspace key.
    pub fn board_rid(&self, key: &str) -> Option<&str> {
        self.board_rids.get(key).map(String::as_str)
    }

    /// The `(name, mode)` of a theme record id.
    pub fn theme_ref(&self, rid: &str) -> Option<&(String, String)> {
        self.themes.get(rid)
    }

    /// The location of a places edge record id.
    pub fn edge(&self, rid: &str) -> Option<&EdgeLocation> {
        self.edges.get(rid)
    }

    /// The places edge record id of one board placement.
    pub fn edge_rid(&self, board_key: &str, placement_id: &str) -> Option<&str> {
        self.edge_rids
            .get(&(board_key.to_string(), placement_id.to_string()))
            .map(String::as_str)
    }

    /// The registry map key of a component record id.
    pub fn component_name(&self, rid: &str) -> Option<&str> {
        self.components.get(rid).map(String::as_str)
    }

    /// Every places edge record id of one board.
    pub fn edges_of_board(&self, board_key: &str) -> Vec<String> {
        self.edges
            .iter()
            .filter(|(_, loc)| loc.board_key == board_key)
            .map(|(rid, _)| rid.clone())
            .collect()
    }

    /// Register (or re-register) a frame record id <-> workspace key.
    pub fn register_frame(&mut self, rid: RecordId, key: String) {
        let rid = rid.to_sql();
        self.frame_rids.insert(key.clone(), rid.clone());
        self.frames.insert(rid, key);
    }

    /// Remove a frame record id and its reverse mapping; returns the key.
    pub fn remove_frame(&mut self, rid: &str) -> Option<String> {
        let key = self.frames.remove(rid)?;
        self.frame_rids.remove(&key);
        Some(key)
    }

    /// Register (or re-register) a board record id <-> workspace key.
    pub fn register_board(&mut self, rid: RecordId, key: String) {
        let rid = rid.to_sql();
        self.board_rids.insert(key.clone(), rid.clone());
        self.boards.insert(rid, key);
    }

    /// Remove a board record id, its reverse mapping and every edge
    /// mapping of the board; returns the key.
    pub fn remove_board(&mut self, rid: &str) -> Option<String> {
        let key = self.boards.remove(rid)?;
        self.board_rids.remove(&key);
        for edge_rid in self.edges_of_board(&key) {
            self.remove_edge(&edge_rid);
        }
        Some(key)
    }

    /// Register a theme record id -> (name, mode).
    pub fn register_theme(&mut self, rid: RecordId, name: String, mode: String) {
        self.themes.insert(rid.to_sql(), (name, mode));
    }

    /// Remove a theme record id; returns its (name, mode).
    pub fn remove_theme(&mut self, rid: &str) -> Option<(String, String)> {
        self.themes.remove(rid)
    }

    /// Register a places edge record id -> location (both directions).
    pub fn register_edge(&mut self, rid: String, location: EdgeLocation) {
        self.edge_rids.insert(
            (location.board_key.clone(), location.placement_id.clone()),
            rid.clone(),
        );
        self.edges.insert(rid, location);
    }

    /// Remove a places edge record id (both directions); returns its location.
    pub fn remove_edge(&mut self, rid: &str) -> Option<EdgeLocation> {
        let location = self.edges.remove(rid)?;
        self.edge_rids
            .remove(&(location.board_key.clone(), location.placement_id.clone()));
        Some(location)
    }

    /// Register a component record id -> registry map key.
    pub fn register_component(&mut self, rid: RecordId, name: String) {
        self.components.insert(rid.to_sql(), name);
    }

    /// Remove a component record id; returns its registry map key.
    pub fn remove_component(&mut self, rid: &str) -> Option<String> {
        self.components.remove(rid)
    }
}

// ---------------------------------------------------------------------------
// Render cache
// ---------------------------------------------------------------------------

/// The pure geometry of one placement, mirroring
/// `canvas::board_canvas::PlacementRect` without the gui module dependency
/// (the conversions live in `board_canvas`).
#[derive(Debug, Clone, PartialEq)]
pub struct CachedRect {
    /// Left offset on the board canvas (px).
    pub x: f32,
    /// Top offset on the board canvas (px).
    pub y: f32,
    /// Effective viewport width (px).
    pub w: f32,
    /// Effective viewport height (px).
    pub h: f32,
    /// The canvas label.
    pub label: String,
    /// Whether the placement's frame reference resolved.
    pub resolved: bool,
}

/// One cached placement geometry, keyed by places-edge record id.
#[derive(Debug, Clone, PartialEq)]
pub struct CachedGeometry {
    /// The board's workspace key.
    pub board_key: String,
    /// The placement short id.
    pub placement_id: String,
    /// The cached geometry.
    pub rect: CachedRect,
}

/// One cached render-plan validity entry, keyed by frame record id.
#[derive(Debug, Clone, PartialEq)]
pub struct CachedPlan {
    /// The places edge record id the plan was built for: a frame placed
    /// twice with different overrides plans differently per placement, so
    /// a lookup for another edge misses and recomputes.
    pub edge_rid: String,
}

/// The render-plan/geometry cache of one open project (Phase 3b-2), keyed
/// by record id: geometry by places-edge record id, render-plan validity by
/// frame record id. Pure data — the gui side holds the planned nodes
/// themselves and consults this cache for validity.
///
/// The canvas is read-only, so every mutation arrives as a live event and
/// invalidation-on-event (driven by [`apply_change`]) is complete; entries
/// are recomputed lazily on the next render after invalidation.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RenderCache {
    /// Geometry per places-edge record id (SQL string form).
    geometry: BTreeMap<String, CachedGeometry>,
    /// Render-plan validity per frame record id (SQL string form).
    plans: BTreeMap<String, CachedPlan>,
}

impl RenderCache {
    /// An empty cache.
    pub fn new() -> Self {
        Self::default()
    }

    /// The cached geometry of a places edge.
    pub fn geometry(&self, edge_rid: &str) -> Option<&CachedGeometry> {
        self.geometry.get(edge_rid)
    }

    /// Store the geometry of a places edge.
    pub fn put_geometry(&mut self, edge_rid: String, entry: CachedGeometry) {
        self.geometry.insert(edge_rid, entry);
    }

    /// Drop the geometry of a places edge; returns whether an entry existed.
    pub fn invalidate_geometry(&mut self, edge_rid: &str) -> bool {
        self.geometry.remove(edge_rid).is_some()
    }

    /// Whether the cached plan of `frame_rid` was built for `edge_rid`.
    pub fn plan_matches(&self, frame_rid: &str, edge_rid: &str) -> bool {
        self.plans
            .get(frame_rid)
            .is_some_and(|plan| plan.edge_rid == edge_rid)
    }

    /// Record that the plan of `frame_rid` was built for `edge_rid`.
    pub fn put_plan(&mut self, frame_rid: String, edge_rid: String) {
        self.plans.insert(frame_rid, CachedPlan { edge_rid });
    }

    /// Drop the render-plan validity of a frame; returns whether an entry
    /// existed.
    pub fn invalidate_plan(&mut self, frame_rid: &str) -> bool {
        self.plans.remove(frame_rid).is_some()
    }

    /// Drop every plan entry built for one of `edge_rids`.
    pub fn invalidate_plans_for_edges(&mut self, edge_rids: &BTreeSet<String>) {
        self.plans
            .retain(|_, plan| !edge_rids.contains(&plan.edge_rid));
    }

    /// Drop every render-plan entry (component and project events: their
    /// content resolves into any frame).
    pub fn invalidate_all_plans(&mut self) {
        self.plans.clear();
    }

    /// The number of cached geometry entries (tests and diagnostics).
    pub fn geometry_len(&self) -> usize {
        self.geometry.len()
    }

    /// The number of cached plan entries (tests and diagnostics).
    pub fn plans_len(&self) -> usize {
        self.plans.len()
    }

    /// The edge a frame's cached plan was built for (tests).
    pub fn plan_edge(&self, frame_rid: &str) -> Option<&str> {
        self.plans.get(frame_rid).map(|plan| plan.edge_rid.as_str())
    }
}

// ---------------------------------------------------------------------------
// Update planning and application
// ---------------------------------------------------------------------------

/// The owning project and `name` field of a just-created record, resolved
/// by the bridge before planning: Create events carry a record id the index
/// does not know yet, so membership cannot be decided from the index.
#[derive(Debug, Clone, PartialEq)]
pub struct CreateInfo {
    /// The owning project record id.
    pub owner: RecordId,
    /// The record's `name` field (the reread key for components).
    pub name: String,
}

/// One store re-read the bridge performs before applying a change.
#[derive(Debug, Clone, PartialEq)]
pub enum Reread {
    /// `get_frame_by_record_id`.
    Frame(RecordId),
    /// `list_placements_for_frame`.
    FramePlaces(RecordId),
    /// `get_board_by_record_id`.
    Board(RecordId),
    /// `list_places` (the board's edge rows, for the index resync).
    BoardPlaces(RecordId),
    /// `get_theme_by_record_id`.
    Theme(RecordId),
    /// `get_place_edge_by_record_id`.
    PlaceEdge(RecordId),
    /// `get_project_by_record_id`.
    Project(RecordId),
    /// `get_component` (by name — application-wide unique).
    Component {
        /// The component record id (for the index registration).
        rid: RecordId,
        /// The registry map key.
        name: String,
    },
}

/// The document(s) fetched for one [`Reread`]. A `None` document means the
/// record is gone and applies as a delete.
#[derive(Debug, Clone, PartialEq)]
pub enum Fetched {
    /// The re-read frame.
    Frame {
        /// The frame record id.
        rid: RecordId,
        /// The frame, or `None` when gone.
        frame: Option<Frame>,
    },
    /// The frame's incoming places edges.
    FramePlaces {
        /// The frame record id.
        rid: RecordId,
        /// The edges pointing at the frame.
        edges: Vec<PlacementEdge>,
    },
    /// The re-read board (placements rebuilt from the edges).
    Board {
        /// The board record id.
        rid: RecordId,
        /// The board, or `None` when gone.
        board: Option<Board>,
    },
    /// The board's places edge rows (`list_places`).
    BoardPlaces {
        /// The board record id.
        rid: RecordId,
        /// The edge rows.
        rows: Vec<Json>,
    },
    /// The re-read theme.
    Theme {
        /// The theme record id.
        rid: RecordId,
        /// The theme, or `None` when gone.
        theme: Option<Theme>,
    },
    /// The re-read places edge.
    PlaceEdge {
        /// The edge record id.
        rid: RecordId,
        /// The edge, or `None` when gone.
        edge: Option<PlacementEdgeRecord>,
    },
    /// The re-read project.
    Project {
        /// The project record id.
        rid: RecordId,
        /// The project, or `None` when gone.
        project: Option<Project>,
    },
    /// The re-read component.
    Component {
        /// The component record id.
        rid: RecordId,
        /// The registry map key.
        name: String,
        /// The component, or `None` when gone.
        component: Option<Component>,
    },
}

/// Variant-specific finders: a record can carry several fetched entries
/// (a frame event re-reads the frame AND its places edges under the same
/// record id), so matching must check the variant, not just the rid.
macro_rules! find_variant {
    ($fetched:expr, $rid:expr, $variant:ident, $field:ident) => {
        $fetched.iter().find_map(|f| match f {
            Fetched::$variant { rid: r, $field, .. } if r == $rid => Some($field),
            _ => None,
        })
    };
}

/// The plan of one live change: whether it belongs to the open project and
/// what to re-read before applying.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Plan {
    /// Whether the event belongs to the open project. Unrelated events
    /// invalidate nothing and are never applied.
    pub related: bool,
    /// The records to re-read from the store before applying. Deletes
    /// never re-read: the index holds everything their removal needs.
    pub rereads: Vec<Reread>,
}

/// The resolved effect of an applied change: what must repaint.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Outcome {
    /// Whether the event belonged to the open project.
    pub related: bool,
    /// Board workspace keys whose canvas content changed.
    pub repaint_boards: BTreeSet<String>,
    /// Whether the project chrome (tab bar, board tabs) changed.
    pub chrome_changed: bool,
    /// Whether the theme documents changed (the bridge rebuilds the
    /// `ThemeSet`).
    pub themes_changed: bool,
    /// Whether the open project itself was deleted (the bridge closes it).
    pub project_deleted: bool,
}

/// Resolve one live [`Change`] against the open project's index: whether it
/// is related and which records to re-read. Pure — no store, no GPUI.
///
/// `create` carries the ownership of a Create event's unknown record id
/// (resolved by the bridge through `Store::record_owner`); it is ignored
/// for Update/Delete, whose membership the index decides. A Create whose
/// owner is another project — or whose ownership could not be resolved —
/// is unrelated.
pub fn plan_change(index: &RecordIndex, change: &Change, create: Option<&CreateInfo>) -> Plan {
    let rid = change.record_id.as_str();
    let known = index.knows_record(change.table, rid);
    let related = match change.action {
        ChangeAction::Create => {
            known || create.is_some_and(|info| info.owner.to_sql() == index.project)
        }
        ChangeAction::Update | ChangeAction::Delete => known,
    };
    if !related {
        return Plan::default();
    }
    let Ok(record) = RecordId::parse_simple(rid) else {
        return Plan::default();
    };
    let rereads = match (change.table, change.action) {
        // Deletes never re-read: the index holds everything the removal
        // needs (the record is gone by definition).
        (_, ChangeAction::Delete) => Vec::new(),
        ("frame", _) => vec![Reread::Frame(record.clone()), Reread::FramePlaces(record)],
        ("places", _) => vec![Reread::PlaceEdge(record)],
        ("theme", _) => vec![Reread::Theme(record)],
        ("board", _) => vec![Reread::Board(record.clone()), Reread::BoardPlaces(record)],
        ("project", _) => vec![Reread::Project(record)],
        ("component", _) => {
            // Updates resolve the name through the index; Creates through
            // the ownership resolution (the record id is unknown yet).
            let name = if known {
                index.component_name(rid).map(str::to_owned)
            } else {
                create.map(|info| info.name.clone())
            };
            match name {
                Some(name) => vec![Reread::Component { rid: record, name }],
                None => Vec::new(),
            }
        }
        // design_system and asset are not rendered by the canvas today:
        // related events carry no rereads and apply as no-ops.
        _ => Vec::new(),
    };
    Plan {
        related: true,
        rereads,
    }
}

/// Apply one live [`Change`] to the open project's state, given the
/// documents the bridge re-read per [`plan_change`]. Pure — no store, no
/// GPUI. Returns what must repaint; unrelated or unapplicable events
/// change nothing.
///
/// Robustness contract: a fetched `None` applies as a delete (the record
/// disappeared between the event and the re-read); a missing [`Fetched`]
/// entry or an unresolvable reference skips the event without panicking —
/// the next event or a lag-driven reload converges the state.
pub fn apply_change(
    index: &mut RecordIndex,
    workspace: &mut Workspace,
    cache: &mut RenderCache,
    change: &Change,
    fetched: &[Fetched],
) -> Outcome {
    let mut outcome = Outcome {
        related: true,
        ..Outcome::default()
    };
    match change.table {
        "frame" => apply_frame(index, workspace, cache, change, fetched, &mut outcome),
        "places" => apply_place_edge(index, workspace, cache, change, fetched, &mut outcome),
        "theme" => apply_theme(index, workspace, cache, change, fetched, &mut outcome),
        "board" => apply_board(index, workspace, cache, change, fetched, &mut outcome),
        "project" => apply_project(index, workspace, cache, change, fetched, &mut outcome),
        "component" => apply_component(index, workspace, cache, change, fetched, &mut outcome),
        // Not rendered by the canvas today: related events are no-ops.
        _ => outcome.related = false,
    }
    outcome
}

/// Remove every placement referencing `frame_key` from every board,
/// invalidating their geometry and index mappings; returns the touched
/// board keys.
fn remove_placements_of_frame(
    index: &mut RecordIndex,
    workspace: &mut Workspace,
    cache: &mut RenderCache,
    frame_rid: &str,
    frame_key: &str,
) -> BTreeSet<String> {
    let mut touched = BTreeSet::new();
    for (board_key, board) in workspace.boards.iter_mut() {
        let (kept, removed): (Vec<Placement>, Vec<Placement>) = std::mem::take(&mut board.frames)
            .into_iter()
            .partition(|placement| placement.frame != frame_key);
        board.frames = kept;
        if removed.is_empty() {
            continue;
        }
        touched.insert(board_key.clone());
        for placement in removed {
            if let Some(edge_rid) = index.edge_rid(board_key, &placement.id).map(str::to_owned) {
                index.remove_edge(&edge_rid);
                cache.invalidate_geometry(&edge_rid);
                if cache.plan_matches(frame_rid, &edge_rid) {
                    cache.invalidate_plan(frame_rid);
                }
            }
        }
    }
    touched
}

/// The frame delete path, shared by Delete events and fetched-`None`
/// records.
fn apply_frame_delete(
    index: &mut RecordIndex,
    workspace: &mut Workspace,
    cache: &mut RenderCache,
    rid: &str,
    outcome: &mut Outcome,
) {
    let Some(key) = index.frame_key(rid).map(str::to_owned) else {
        outcome.related = false;
        return;
    };
    workspace.frames.retain(|(k, _)| k != &key);
    if let Some(project) = &mut workspace.project
        && let Some(frames) = &mut project.frames
    {
        frames.retain(|f| f != &key);
        if frames.is_empty() {
            project.frames = None;
        }
    }
    outcome.repaint_boards.extend(remove_placements_of_frame(
        index, workspace, cache, rid, &key,
    ));
    cache.invalidate_plan(rid);
    index.remove_frame(rid);
}

/// Insert or replace a workspace frame, keeping the name-sorted order
/// `load_workspace` reconstructs.
fn upsert_frame(workspace: &mut Workspace, key: String, frame: Frame) {
    match workspace.frames.iter_mut().find(|(k, _)| k == &key) {
        Some((_, existing)) => *existing = frame,
        None => {
            workspace.frames.push((key, frame));
            workspace.frames.sort_by(|a, b| a.0.cmp(&b.0));
        }
    }
}

/// Record `key` in the project's frame list (name-sorted, `None` when
/// empty — the `load_workspace` reconstruction shape).
fn add_project_frame(workspace: &mut Workspace, key: &str) {
    if let Some(project) = &mut workspace.project {
        let frames = project.frames.get_or_insert_with(Vec::new);
        if !frames.iter().any(|f| f == key) {
            frames.push(key.to_string());
            frames.sort();
        }
    }
}

fn apply_frame(
    index: &mut RecordIndex,
    workspace: &mut Workspace,
    cache: &mut RenderCache,
    change: &Change,
    fetched: &[Fetched],
    outcome: &mut Outcome,
) {
    let rid = change.record_id.as_str();
    let Ok(record) = RecordId::parse_simple(rid) else {
        outcome.related = false;
        return;
    };
    if change.action == ChangeAction::Delete {
        apply_frame_delete(index, workspace, cache, rid, outcome);
        return;
    }
    let frame = match find_variant!(fetched, &record, Frame, frame) {
        Some(Some(frame)) => frame.clone(),
        // Gone between the event and the re-read: apply as a delete.
        Some(None) => {
            apply_frame_delete(index, workspace, cache, rid, outcome);
            return;
        }
        // Not re-read (defensive): nothing to apply.
        None => return,
    };
    let key = frame_file_name(&frame.id);
    // A renamed frame moves keys: drop the old entry first (the CRUD layer
    // upserts by name, so a rename arrives as Create with the old record
    // lingering — the canvas mirrors what the store holds).
    if let Some(old_key) = index.frame_key(rid).map(str::to_owned)
        && old_key != key
    {
        workspace.frames.retain(|(k, _)| k != &old_key);
        if let Some(project) = &mut workspace.project
            && let Some(frames) = &mut project.frames
        {
            frames.retain(|f| f != &old_key);
        }
    }
    index.register_frame(record.clone(), key.clone());
    upsert_frame(workspace, key.clone(), frame);
    add_project_frame(workspace, &key);
    // The affected placements: the authoritative incoming edges when the
    // bridge re-read them, else the index/workspace scan.
    let mut affected: Vec<(String, String)> = Vec::new();
    match find_variant!(fetched, &record, FramePlaces, edges) {
        Some(edges) => {
            for edge in edges {
                let Some(edge_rid) = edge.edge.get("id").and_then(Json::as_str) else {
                    continue;
                };
                let board_rid = edge.board.to_sql();
                let Some(board_key) = index.board_key(&board_rid).map(str::to_owned) else {
                    continue;
                };
                // Register mappings the index does not know yet (an edge
                // created after the open whose own event is still in
                // flight): the re-read is the authoritative current state.
                if index.edge(edge_rid).is_none()
                    && let Some(placement_id) = edge.edge.get("name").and_then(Json::as_str)
                {
                    index.register_edge(
                        edge_rid.to_string(),
                        EdgeLocation {
                            board_key: board_key.clone(),
                            placement_id: placement_id.to_string(),
                            frame_rid: rid.to_string(),
                        },
                    );
                }
                affected.push((board_key, edge_rid.to_string()));
            }
        }
        _ => {
            for (board_key, board) in &workspace.boards {
                for placement in &board.frames {
                    if placement.frame == key {
                        outcome.repaint_boards.insert(board_key.clone());
                        if let Some(edge_rid) = index.edge_rid(board_key, &placement.id) {
                            affected.push((board_key.clone(), edge_rid.to_string()));
                        }
                    }
                }
            }
        }
    }
    for (board_key, edge_rid) in affected {
        cache.invalidate_geometry(&edge_rid);
        outcome.repaint_boards.insert(board_key);
    }
    cache.invalidate_plan(rid);
}

/// Insert or replace a board placement, keeping the edge-name order
/// `load_workspace` reconstructs (placements emit by edge name).
fn upsert_placement(board: &mut Board, placement: Placement) {
    match board
        .frames
        .iter_mut()
        .find(|existing| existing.id == placement.id)
    {
        Some(existing) => *existing = placement,
        None => {
            let position = board
                .frames
                .iter()
                .position(|existing| existing.id > placement.id)
                .unwrap_or(board.frames.len());
            board.frames.insert(position, placement);
        }
    }
}

/// The places edge delete path, shared by Delete events and fetched-`None`
/// records.
fn apply_edge_delete(
    index: &mut RecordIndex,
    workspace: &mut Workspace,
    cache: &mut RenderCache,
    rid: &str,
    outcome: &mut Outcome,
) {
    let Some(location) = index.edge(rid).cloned() else {
        outcome.related = false;
        return;
    };
    index.remove_edge(rid);
    cache.invalidate_geometry(rid);
    if cache.plan_matches(&location.frame_rid, rid) {
        cache.invalidate_plan(&location.frame_rid);
    }
    if let Some((_, board)) = workspace
        .boards
        .iter_mut()
        .find(|(key, _)| key == &location.board_key)
    {
        board
            .frames
            .retain(|placement| placement.id != location.placement_id);
    }
    outcome.repaint_boards.insert(location.board_key);
}

fn apply_place_edge(
    index: &mut RecordIndex,
    workspace: &mut Workspace,
    cache: &mut RenderCache,
    change: &Change,
    fetched: &[Fetched],
    outcome: &mut Outcome,
) {
    let rid = change.record_id.as_str();
    let Ok(record) = RecordId::parse_simple(rid) else {
        outcome.related = false;
        return;
    };
    if change.action == ChangeAction::Delete {
        apply_edge_delete(index, workspace, cache, rid, outcome);
        return;
    }
    let edge = match find_variant!(fetched, &record, PlaceEdge, edge) {
        Some(Some(edge)) => edge.clone(),
        Some(None) => {
            apply_edge_delete(index, workspace, cache, rid, outcome);
            return;
        }
        None => return,
    };
    // Both endpoints must be known to the open project; an edge whose
    // board or frame event is still in flight is skipped (the board
    // resync or the next event converges).
    let board_rid = edge.board.to_sql();
    let frame_rid = edge.frame.to_sql();
    let Some(board_key) = index.board_key(&board_rid).map(str::to_owned) else {
        return;
    };
    let Some(frame_key) = index.frame_key(&frame_rid).map(str::to_owned) else {
        return;
    };
    let Some(name) = edge.edge.get("name").and_then(Json::as_str) else {
        return;
    };
    let Some(body) = edge.edge.as_object() else {
        return;
    };
    let Ok(placement) = placement_from_edge(body, frame_key) else {
        return;
    };
    // An Update keeps its endpoints and name (the CRUD layer re-relates
    // on change, which arrives as Delete + Create); defend against a
    // moved placement anyway.
    if let Some(previous) = index.edge(rid).cloned()
        && previous.placement_id != name
        && let Some((_, board)) = workspace
            .boards
            .iter_mut()
            .find(|(key, _)| key == &previous.board_key)
    {
        board
            .frames
            .retain(|existing| existing.id != previous.placement_id);
    }
    if let Some((_, board)) = workspace
        .boards
        .iter_mut()
        .find(|(key, _)| key == &board_key)
    {
        upsert_placement(board, placement);
    }
    index.register_edge(
        rid.to_string(),
        EdgeLocation {
            board_key: board_key.clone(),
            placement_id: name.to_string(),
            frame_rid: frame_rid.clone(),
        },
    );
    cache.invalidate_geometry(rid);
    if cache.plan_matches(&frame_rid, rid) {
        cache.invalidate_plan(&frame_rid);
    }
    outcome.repaint_boards.insert(board_key);
}

/// The boards and frame record ids a theme `(name, mode)` affects: the
/// frames referencing it directly plus the placements whose *effective*
/// theme ref (frame theme name + placement mode override) matches.
fn theme_affected(
    index: &RecordIndex,
    workspace: &Workspace,
    name: &str,
    mode: &str,
) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut boards = BTreeSet::new();
    let mut frame_rids = BTreeSet::new();
    for (frame_key, frame) in &workspace.frames {
        if frame.theme.name == name
            && frame.theme.mode == mode
            && let Some(frame_rid) = index.frame_rid(frame_key)
        {
            frame_rids.insert(frame_rid.to_string());
        }
    }
    for (board_key, board) in &workspace.boards {
        for placement in &board.frames {
            let Some((frame_key, frame)) = workspace
                .frames
                .iter()
                .find(|(key, _)| key == &placement.frame)
            else {
                continue;
            };
            let effective_mode = placement.mode.as_deref().unwrap_or(&frame.theme.mode);
            if frame.theme.name == name && effective_mode == mode {
                boards.insert(board_key.clone());
                if let Some(frame_rid) = index.frame_rid(frame_key) {
                    frame_rids.insert(frame_rid.to_string());
                }
            }
        }
    }
    (boards, frame_rids)
}

/// The theme delete path, shared by Delete events and fetched-`None`
/// records.
fn apply_theme_delete(
    index: &mut RecordIndex,
    workspace: &mut Workspace,
    cache: &mut RenderCache,
    rid: &str,
    outcome: &mut Outcome,
) {
    let Some((name, mode)) = index.remove_theme(rid) else {
        outcome.related = false;
        return;
    };
    workspace
        .themes
        .retain(|theme| !(theme.name == name && theme.mode == mode));
    outcome.themes_changed = true;
    // A deleted theme can still be referenced by placement mode overrides
    // (plain strings, not hardened links): their plans are invalidated so
    // they re-resolve against the remaining themes.
    let (boards, frame_rids) = theme_affected(index, workspace, &name, &mode);
    for frame_rid in frame_rids {
        cache.invalidate_plan(&frame_rid);
    }
    outcome.repaint_boards.extend(boards);
}

fn apply_theme(
    index: &mut RecordIndex,
    workspace: &mut Workspace,
    cache: &mut RenderCache,
    change: &Change,
    fetched: &[Fetched],
    outcome: &mut Outcome,
) {
    let rid = change.record_id.as_str();
    let Ok(record) = RecordId::parse_simple(rid) else {
        outcome.related = false;
        return;
    };
    if change.action == ChangeAction::Delete {
        apply_theme_delete(index, workspace, cache, rid, outcome);
        return;
    }
    let theme = match find_variant!(fetched, &record, Theme, theme) {
        Some(Some(theme)) => theme.clone(),
        Some(None) => {
            apply_theme_delete(index, workspace, cache, rid, outcome);
            return;
        }
        None => return,
    };
    index.register_theme(record.clone(), theme.name.clone(), theme.mode.clone());
    match workspace
        .themes
        .iter_mut()
        .find(|existing| existing.name == theme.name && existing.mode == theme.mode)
    {
        Some(existing) => *existing = theme.clone(),
        None => workspace.themes.push(theme.clone()),
    }
    // The name-sorted order load_workspace reconstructs.
    workspace
        .themes
        .sort_by_key(|theme| theme_file_name(&theme.name, &theme.mode, theme.extends.as_deref()));
    outcome.themes_changed = true;
    // Geometry does not depend on themes (position + viewport only): only
    // render plans are invalidated.
    let (boards, frame_rids) = theme_affected(index, workspace, &theme.name, &theme.mode);
    for frame_rid in frame_rids {
        cache.invalidate_plan(&frame_rid);
    }
    outcome.repaint_boards.extend(boards);
}

/// Insert or replace a workspace board, preserving the `project.boards`
/// menu order; a new board absent from the list is appended to both (the
/// store's `project.boards` array is only rewritten by the next project
/// save — the canvas mirrors what the store holds).
fn upsert_board(workspace: &mut Workspace, key: String, board: Board) {
    if let Some((_, existing)) = workspace.boards.iter_mut().find(|(k, _)| k == &key) {
        *existing = board;
        return;
    }
    let order = workspace
        .project
        .as_ref()
        .map(|project| project.boards.clone())
        .unwrap_or_default();
    let position = order
        .iter()
        .position(|listed| listed == &key)
        .map(|index| index.min(workspace.boards.len()))
        .unwrap_or(workspace.boards.len());
    workspace.boards.insert(position, (key.clone(), board));
    if let Some(project) = &mut workspace.project
        && !project.boards.contains(&key)
    {
        project.boards.push(key);
    }
}

/// The board delete path, shared by Delete events and fetched-`None`
/// records.
fn apply_board_delete(
    index: &mut RecordIndex,
    workspace: &mut Workspace,
    cache: &mut RenderCache,
    rid: &str,
    outcome: &mut Outcome,
) {
    let Some(key) = index.board_key(rid).map(str::to_owned) else {
        outcome.related = false;
        return;
    };
    // Invalidate the board's edges before the index drops their mappings.
    let edge_set: BTreeSet<String> = index.edges_of_board(&key).into_iter().collect();
    for edge_rid in &edge_set {
        cache.invalidate_geometry(edge_rid);
    }
    cache.invalidate_plans_for_edges(&edge_set);
    index.remove_board(rid);
    workspace.boards.retain(|(k, _)| k != &key);
    if let Some(project) = &mut workspace.project {
        project.boards.retain(|listed| listed != &key);
    }
    // The board is gone: no board repaints, but the tab bar changes.
    outcome.chrome_changed = true;
}

fn apply_board(
    index: &mut RecordIndex,
    workspace: &mut Workspace,
    cache: &mut RenderCache,
    change: &Change,
    fetched: &[Fetched],
    outcome: &mut Outcome,
) {
    let rid = change.record_id.as_str();
    let Ok(record) = RecordId::parse_simple(rid) else {
        outcome.related = false;
        return;
    };
    if change.action == ChangeAction::Delete {
        apply_board_delete(index, workspace, cache, rid, outcome);
        return;
    }
    let board = match find_variant!(fetched, &record, Board, board) {
        Some(Some(board)) => board.clone(),
        Some(None) => {
            apply_board_delete(index, workspace, cache, rid, outcome);
            return;
        }
        None => return,
    };
    let key = board_file_name(&board.meta.id);
    if let Some(old_key) = index.board_key(rid).map(str::to_owned)
        && old_key != key
    {
        workspace.boards.retain(|(k, _)| k != &old_key);
        if let Some(project) = &mut workspace.project {
            project.boards.retain(|listed| listed != &old_key);
        }
    }
    index.register_board(record.clone(), key.clone());
    upsert_board(workspace, key.clone(), board);
    // Resync the board's edge mappings from the re-read rows: a board
    // re-read rebuilds its placements wholesale, so its edges are the
    // authoritative current set.
    let mut fresh: BTreeMap<String, (String, String)> = BTreeMap::new();
    if let Some(rows) = find_variant!(fetched, &record, BoardPlaces, rows) {
        for row in rows {
            let (Some(edge_rid), Some(name), Some(out)) = (
                row.get("id").and_then(Json::as_str),
                row.get("name").and_then(Json::as_str),
                row.get("out").and_then(Json::as_str),
            ) else {
                continue;
            };
            fresh.insert(edge_rid.to_string(), (name.to_string(), out.to_string()));
        }
    }
    let stale: Vec<String> = index
        .edges_of_board(&key)
        .into_iter()
        .filter(|edge_rid| !fresh.contains_key(edge_rid))
        .collect();
    for edge_rid in stale {
        index.remove_edge(&edge_rid);
        cache.invalidate_geometry(&edge_rid);
    }
    let mut edge_set = BTreeSet::new();
    for (edge_rid, (placement_id, frame_rid)) in fresh {
        index.register_edge(
            edge_rid.clone(),
            EdgeLocation {
                board_key: key.clone(),
                placement_id,
                frame_rid,
            },
        );
        // The board re-read may have moved any of its placements:
        // conservatively invalidate all of the board's geometry.
        cache.invalidate_geometry(&edge_rid);
        edge_set.insert(edge_rid);
    }
    cache.invalidate_plans_for_edges(&edge_set);
    outcome.repaint_boards.insert(key);
    outcome.chrome_changed = true;
}

fn apply_project(
    index: &mut RecordIndex,
    workspace: &mut Workspace,
    cache: &mut RenderCache,
    change: &Change,
    fetched: &[Fetched],
    outcome: &mut Outcome,
) {
    let rid = change.record_id.as_str();
    if rid != index.project {
        outcome.related = false;
        return;
    }
    if change.action == ChangeAction::Delete {
        outcome.project_deleted = true;
        outcome.chrome_changed = true;
        return;
    }
    let Ok(record) = RecordId::parse_simple(rid) else {
        outcome.related = false;
        return;
    };
    let project = match find_variant!(fetched, &record, Project, project) {
        Some(Some(project)) => project.clone(),
        Some(None) => {
            outcome.project_deleted = true;
            outcome.chrome_changed = true;
            return;
        }
        None => return,
    };
    workspace.project = Some(project);
    // The menu order lives on the project: re-sort the workspace boards.
    if let Some(project) = &workspace.project {
        let order = project.boards.clone();
        workspace.boards.sort_by_key(|(key, _)| {
            order
                .iter()
                .position(|listed| listed == key)
                .unwrap_or(usize::MAX)
        });
    }
    outcome.chrome_changed = true;
    // Project defaults feed evaluation: conservatively invalidate every
    // plan and repaint every board.
    cache.invalidate_all_plans();
    for (key, _) in &workspace.boards {
        outcome.repaint_boards.insert(key.clone());
    }
    let _ = index;
}

/// Insert or replace a component in the project registry. DB-loaded
/// workspaces carry exactly one reconstructed registry (the export
/// convention); a workspace without one gains it at the conventional key.
fn upsert_component(workspace: &mut Workspace, name: String, component: Component) {
    if let Some((_, registry)) = workspace.registries.first_mut() {
        registry.components.insert(name, component);
        return;
    }
    let mut components = BTreeMap::new();
    components.insert(name, component);
    workspace.registries.push((
        EXPORTED_REGISTRY_FILE.to_string(),
        ComponentRegistry {
            schema_version: None,
            components,
        },
    ));
    if let Some(project) = &mut workspace.project {
        project.components_dir = Some(EXPORTED_COMPONENTS_DIR.to_string());
    }
}

fn apply_component(
    index: &mut RecordIndex,
    workspace: &mut Workspace,
    cache: &mut RenderCache,
    change: &Change,
    fetched: &[Fetched],
    outcome: &mut Outcome,
) {
    let rid = change.record_id.as_str();
    let Ok(record) = RecordId::parse_simple(rid) else {
        outcome.related = false;
        return;
    };
    if change.action == ChangeAction::Delete {
        let Some(name) = index.remove_component(rid) else {
            outcome.related = false;
            return;
        };
        if let Some((_, registry)) = workspace.registries.first_mut() {
            registry.components.remove(&name);
        }
    } else {
        let entry = fetched.iter().find_map(|f| match f {
            Fetched::Component {
                rid: r,
                name,
                component,
            } if r == &record => Some((name, component)),
            _ => None,
        });
        let (name, component) = match entry {
            Some((name, Some(component))) => (name.clone(), component.clone()),
            Some((_, None)) => {
                // Gone between the event and the re-read: apply as a delete.
                if let Some(name) = index.remove_component(rid)
                    && let Some((_, registry)) = workspace.registries.first_mut()
                {
                    registry.components.remove(&name);
                }
                cache.invalidate_all_plans();
                for (key, _) in &workspace.boards {
                    outcome.repaint_boards.insert(key.clone());
                }
                return;
            }
            None => return,
        };
        index.register_component(record.clone(), name.clone());
        upsert_component(workspace, name, component);
    }
    // Component content resolves into any frame through the project
    // registry: invalidate every plan and repaint every board. Geometry
    // does not depend on components.
    cache.invalidate_all_plans();
    for (key, _) in &workspace.boards {
        outcome.repaint_boards.insert(key.clone());
    }
}

/// Fetch every [`Reread`] of a plan from the store, in order (Phase 3b-2).
///
/// This is the module's only store touchpoint, at the edge: the
/// affected-set resolution and the cache above stay store-free. The canvas
/// bridge runs this on the store's dedicated runtime and awaits the task's
/// `JoinHandle` from the GPUI executor (both runtime-agnostic); tests await
/// it directly.
pub async fn fetch_rereads(
    store: &Store,
    rereads: &[Reread],
) -> Result<Vec<Fetched>, StorageError> {
    let mut fetched = Vec::with_capacity(rereads.len());
    for reread in rereads {
        let entry = match reread {
            Reread::Frame(rid) => Fetched::Frame {
                rid: rid.clone(),
                frame: store.get_frame_by_record_id(rid).await?,
            },
            Reread::FramePlaces(rid) => Fetched::FramePlaces {
                rid: rid.clone(),
                edges: store.list_placements_for_frame(rid).await?,
            },
            Reread::Board(rid) => Fetched::Board {
                rid: rid.clone(),
                board: store.get_board_by_record_id(rid).await?,
            },
            Reread::BoardPlaces(rid) => Fetched::BoardPlaces {
                rid: rid.clone(),
                rows: store.list_places(rid).await?,
            },
            Reread::Theme(rid) => Fetched::Theme {
                rid: rid.clone(),
                theme: store.get_theme_by_record_id(rid).await?,
            },
            Reread::PlaceEdge(rid) => Fetched::PlaceEdge {
                rid: rid.clone(),
                edge: store.get_place_edge_by_record_id(rid).await?,
            },
            Reread::Project(rid) => Fetched::Project {
                rid: rid.clone(),
                project: store.get_project_by_record_id(rid).await?,
            },
            Reread::Component { rid, name } => Fetched::Component {
                rid: rid.clone(),
                name: name.clone(),
                component: store
                    .get_component(name)
                    .await?
                    .map(|(_, component)| component),
            },
        };
        fetched.push(entry);
    }
    Ok(fetched)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::Document;
    use crate::values::Position;

    // -- Fixtures ------------------------------------------------------------

    /// A frame parsed from its IR JSON form (the CRUD tests' shape).
    fn frame(id: &str, theme_name: &str, theme_mode: &str) -> Frame {
        let doc = Document::from_json(&format!(
            r#"{{"Frame":{{"id":"{id}","theme":{{"name":"{theme_name}","mode":"{theme_mode}"}},"viewport":{{"preset":"desktop"}},"root":{{"id":"root","type":"page"}}}}}}"#
        ))
        .unwrap();
        let Document::Frame(frame) = doc else {
            panic!("expected Frame")
        };
        *frame
    }

    fn theme(name: &str, mode: &str) -> Theme {
        let doc = Document::from_json(&format!(
            r#"{{"Theme":{{"name":"{name}","mode":"{mode}"}}}}"#
        ))
        .unwrap();
        let Document::Theme(theme) = doc else {
            panic!("expected Theme")
        };
        theme
    }

    fn placement(id: &str, frame_path: &str, x: i64, y: i64) -> Placement {
        Placement {
            id: id.into(),
            frame: frame_path.into(),
            position: Position { x, y },
            viewport: None,
            mode: None,
            state: None,
        }
    }

    fn board(id: &str, project: &str, placements: Vec<Placement>) -> Board {
        let doc = Document::from_json(&format!(
            r#"{{"Board":{{"meta":{{"id":"{id}"}},"parent":{{"project":"{project}"}},"frames":[]}}}}"#
        ))
        .unwrap();
        let Document::Board(mut board) = doc else {
            panic!("expected Board")
        };
        board.frames = placements;
        board
    }

    fn project(id: &str, boards: &[&str], frames: &[&str]) -> Project {
        let doc = Document::from_json(&format!(
            r#"{{"Project":{{"schema_version":"1.0.0","meta":{{"id":"{id}","name":"Test","author":"a","created":"2026-12-21","updated":"2026-12-21"}},"defaults":{{"theme":"brand","mode":"light"}},"boards":{:?},"frames":{:?}}}}}"#,
            boards, frames
        ))
        .unwrap();
        let Document::Project(project) = doc else {
            panic!("expected Project")
        };
        project
    }

    /// The fixture workspace: project `app` with theme brand/light, frames
    /// `hello` + `list`, board `main` placing hello (p1) and list (p2),
    /// board `side` placing hello (p3).
    fn fixture_workspace() -> Workspace {
        Workspace {
            project: Some(project(
                "app",
                &["main.board.json", "side.board.json"],
                &["hello.frame.json", "list.frame.json"],
            )),
            boards: vec![
                (
                    "main.board.json".to_string(),
                    board(
                        "main",
                        "app",
                        vec![
                            placement("p1", "hello.frame.json", 0, 0),
                            placement("p2", "list.frame.json", 100, 0),
                        ],
                    ),
                ),
                (
                    "side.board.json".to_string(),
                    board(
                        "side",
                        "app",
                        vec![placement("p3", "hello.frame.json", 0, 500)],
                    ),
                ),
            ],
            frames: vec![
                (
                    "hello.frame.json".to_string(),
                    frame("hello", "brand", "light"),
                ),
                (
                    "list.frame.json".to_string(),
                    frame("list", "brand", "light"),
                ),
            ],
            registries: Vec::new(),
            design_system: None,
            themes: vec![theme("brand", "light")],
        }
    }

    /// Record ids of the fixture, in the SQL string form the events carry.
    const PROJECT_RID: &str = "project:app1";
    const HELLO_RID: &str = "frame:hello1";
    const LIST_RID: &str = "frame:list1";
    const MAIN_RID: &str = "board:main1";
    const SIDE_RID: &str = "board:side1";
    const THEME_RID: &str = "theme:brand1";
    const E1_RID: &str = "places:e1";
    const E2_RID: &str = "places:e2";
    const E3_RID: &str = "places:e3";

    fn rid(sql: &str) -> RecordId {
        RecordId::parse_simple(sql).expect("parse record id")
    }

    /// One fixture edge row.
    fn edge_record(
        id: &str,
        board: &str,
        frame: &str,
        name: &str,
        x: i64,
        y: i64,
    ) -> PlacementEdgeRecord {
        PlacementEdgeRecord {
            id: rid(id),
            board: rid(board),
            frame: rid(frame),
            edge: serde_json::json!({
                "id": id,
                "name": name,
                "position": { "x": x, "y": y },
            }),
        }
    }

    /// The fixture's record rows, matching [`fixture_workspace`].
    fn fixture_records() -> ProjectRecords {
        ProjectRecords {
            project: rid(PROJECT_RID),
            project_name: "app".to_string(),
            boards: vec![
                (rid(MAIN_RID), "main".to_string()),
                (rid(SIDE_RID), "side".to_string()),
            ],
            frames: vec![
                (rid(HELLO_RID), "hello".to_string()),
                (rid(LIST_RID), "list".to_string()),
            ],
            themes: vec![(rid(THEME_RID), "brand".to_string(), "light".to_string())],
            placements: vec![
                edge_record(E1_RID, MAIN_RID, HELLO_RID, "p1", 0, 0),
                edge_record(E2_RID, MAIN_RID, LIST_RID, "p2", 100, 0),
                edge_record(E3_RID, SIDE_RID, HELLO_RID, "p3", 0, 500),
            ],
            components: Vec::new(),
        }
    }

    fn fixture_index() -> RecordIndex {
        RecordIndex::from_records(&fixture_records())
    }

    fn change(table: &'static str, record_id: &str, action: ChangeAction) -> Change {
        Change {
            table,
            record_id: record_id.to_string(),
            action,
        }
    }

    /// A cache pre-filled with geometry for every fixture edge and plans
    /// for both frames (each plan built for the frame's first edge).
    fn filled_cache() -> RenderCache {
        let mut cache = RenderCache::new();
        for (edge_rid, board_key, placement_id) in [
            (E1_RID, "main.board.json", "p1"),
            (E2_RID, "main.board.json", "p2"),
            (E3_RID, "side.board.json", "p3"),
        ] {
            cache.put_geometry(
                edge_rid.to_string(),
                CachedGeometry {
                    board_key: board_key.to_string(),
                    placement_id: placement_id.to_string(),
                    rect: CachedRect {
                        x: 0.0,
                        y: 0.0,
                        w: 100.0,
                        h: 100.0,
                        label: placement_id.to_string(),
                        resolved: true,
                    },
                },
            );
        }
        cache.put_plan(HELLO_RID.to_string(), E1_RID.to_string());
        cache.put_plan(LIST_RID.to_string(), E2_RID.to_string());
        cache
    }

    // -- Index ---------------------------------------------------------------

    #[test]
    fn index_maps_record_ids_to_workspace_keys_and_back() {
        let index = fixture_index();
        assert_eq!(index.project, PROJECT_RID);
        assert_eq!(index.project_name, "app");
        assert_eq!(index.frame_key(HELLO_RID), Some("hello.frame.json"));
        assert_eq!(index.frame_rid("hello.frame.json"), Some(HELLO_RID));
        assert_eq!(index.board_key(MAIN_RID), Some("main.board.json"));
        assert_eq!(
            index.theme_ref(THEME_RID),
            Some(&("brand".to_string(), "light".to_string()))
        );
        assert_eq!(
            index.edge(E1_RID),
            Some(&EdgeLocation {
                board_key: "main.board.json".to_string(),
                placement_id: "p1".to_string(),
                frame_rid: HELLO_RID.to_string(),
            })
        );
        assert_eq!(index.edge_rid("main.board.json", "p1"), Some(E1_RID));
        assert_eq!(index.edge_rid("side.board.json", "p3"), Some(E3_RID));
        assert_eq!(
            index.edges_of_board("main.board.json"),
            vec![E1_RID, E2_RID]
        );
        assert!(index.knows_record("frame", HELLO_RID));
        assert!(!index.knows_record("frame", "frame:other"));
        assert!(!index.knows_record("design_system", "design_system:ds1"));
    }

    // -- Planning ------------------------------------------------------------

    #[test]
    fn frame_update_plans_the_frame_and_its_placements_rereads() {
        let index = fixture_index();
        let plan = plan_change(
            &index,
            &change("frame", HELLO_RID, ChangeAction::Update),
            None,
        );
        assert!(plan.related);
        assert_eq!(
            plan.rereads,
            vec![
                Reread::Frame(rid(HELLO_RID)),
                Reread::FramePlaces(rid(HELLO_RID))
            ]
        );
    }

    #[test]
    fn an_event_for_an_unknown_record_is_unrelated() {
        let index = fixture_index();
        for table in ["frame", "board", "theme", "places", "component"] {
            let plan = plan_change(
                &index,
                &change(table, &format!("{table}:nope"), ChangeAction::Update),
                None,
            );
            assert!(!plan.related, "{table} update of an unknown record");
            assert!(plan.rereads.is_empty());
            let plan = plan_change(
                &index,
                &change(table, &format!("{table}:nope"), ChangeAction::Delete),
                None,
            );
            assert!(!plan.related, "{table} delete of an unknown record");
        }
    }

    #[test]
    fn untracked_tables_are_unrelated() {
        let index = fixture_index();
        for table in ["design_system", "asset", "revision", "meta"] {
            let plan = plan_change(
                &index,
                &change(table, &format!("{table}:x1"), ChangeAction::Update),
                None,
            );
            assert!(!plan.related, "{table} must not be tracked");
        }
    }

    #[test]
    fn creates_are_routed_by_their_owning_project() {
        let index = fixture_index();
        let event = change("frame", "frame:new1", ChangeAction::Create);
        // Another project's frame: unrelated.
        let other = CreateInfo {
            owner: rid("project:other1"),
            name: "new".to_string(),
        };
        assert!(!plan_change(&index, &event, Some(&other)).related);
        // This project's frame: related, with the frame rereads.
        let own = CreateInfo {
            owner: rid(PROJECT_RID),
            name: "new".to_string(),
        };
        let plan = plan_change(&index, &event, Some(&own));
        assert!(plan.related);
        assert_eq!(plan.rereads.len(), 2);
        // Ownership unresolved: unrelated (defensive).
        assert!(!plan_change(&index, &event, None).related);
    }

    #[test]
    fn deletes_never_reread() {
        let index = fixture_index();
        for (table, record_id) in [
            ("frame", HELLO_RID),
            ("board", MAIN_RID),
            ("theme", THEME_RID),
            ("places", E1_RID),
            ("project", PROJECT_RID),
        ] {
            let plan = plan_change(
                &index,
                &change(table, record_id, ChangeAction::Delete),
                None,
            );
            assert!(plan.related, "{table} delete of a known record");
            assert!(plan.rereads.is_empty(), "{table} delete re-reads nothing");
        }
    }

    #[test]
    fn component_events_reread_by_name() {
        let mut index = fixture_index();
        index.register_component(rid("component:btn1"), "btn".to_string());
        let plan = plan_change(
            &index,
            &change("component", "component:btn1", ChangeAction::Update),
            None,
        );
        assert_eq!(
            plan.rereads,
            vec![Reread::Component {
                rid: rid("component:btn1"),
                name: "btn".to_string()
            }]
        );
        // A create resolves the name through the ownership resolution.
        let create = CreateInfo {
            owner: rid(PROJECT_RID),
            name: "new_btn".to_string(),
        };
        let plan = plan_change(
            &index,
            &change("component", "component:new1", ChangeAction::Create),
            Some(&create),
        );
        assert_eq!(
            plan.rereads,
            vec![Reread::Component {
                rid: rid("component:new1"),
                name: "new_btn".to_string()
            }]
        );
    }

    // -- Apply: frames --------------------------------------------------------

    /// The fixture's hello-frame incoming edges (p1 on main, p3 on side).
    fn hello_edges() -> Vec<PlacementEdge> {
        vec![
            PlacementEdge {
                board: rid(MAIN_RID),
                edge: serde_json::json!({
                    "id": E1_RID,
                    "name": "p1",
                    "position": { "x": 0, "y": 0 },
                }),
            },
            PlacementEdge {
                board: rid(SIDE_RID),
                edge: serde_json::json!({
                    "id": E3_RID,
                    "name": "p3",
                    "position": { "x": 0, "y": 500 },
                }),
            },
        ]
    }

    #[test]
    fn frame_event_invalidates_exactly_its_placements() {
        // The update below changes ONLY the frame title — doubling as the
        // issue-#41 live-title path proof: a rename arriving via live
        // query must invalidate the cached geometry/plans and mark the
        // placing boards for repaint, so the next render re-derives the
        // placement labels and the frame title overlays from the replaced
        // workspace frame (the content-level half is proven by
        // canvas::custom_canvas's title-overlay tests).
        let mut index = fixture_index();
        let mut workspace = fixture_workspace();
        let mut cache = filled_cache();

        let mut updated = frame("hello", "brand", "light");
        updated.title = Some("Hello v2".to_string());
        let outcome = apply_change(
            &mut index,
            &mut workspace,
            &mut cache,
            &change("frame", HELLO_RID, ChangeAction::Update),
            &[
                Fetched::Frame {
                    rid: rid(HELLO_RID),
                    frame: Some(updated),
                },
                Fetched::FramePlaces {
                    rid: rid(HELLO_RID),
                    edges: hello_edges(),
                },
            ],
        );

        assert!(outcome.related);
        // Exactly the boards placing the hello frame repaint.
        assert_eq!(
            outcome.repaint_boards,
            BTreeSet::from(["main.board.json".to_string(), "side.board.json".to_string()])
        );
        // Exactly the hello frame's placements lost their geometry; the
        // list frame's placement (p2) keeps its entry.
        assert!(cache.geometry(E1_RID).is_none(), "p1 invalidated");
        assert!(cache.geometry(E3_RID).is_none(), "p3 invalidated");
        assert!(cache.geometry(E2_RID).is_some(), "p2 untouched");
        assert_eq!(cache.geometry_len(), 1);
        // The hello frame's plan is invalidated; the list frame's stays.
        assert!(cache.plan_edge(HELLO_RID).is_none());
        assert_eq!(cache.plan_edge(LIST_RID), Some(E2_RID));
        // The workspace frame was replaced, the other frame untouched.
        let hello = &workspace
            .frames
            .iter()
            .find(|(key, _)| key == "hello.frame.json")
            .expect("hello frame")
            .1;
        assert_eq!(hello.title, Some("Hello v2".to_string()));
        let list = &workspace
            .frames
            .iter()
            .find(|(key, _)| key == "list.frame.json")
            .expect("list frame")
            .1;
        assert_eq!(list.title, None);
    }

    #[test]
    fn frame_delete_removes_the_frame_and_its_placements() {
        let mut index = fixture_index();
        let mut workspace = fixture_workspace();
        let mut cache = filled_cache();

        let outcome = apply_change(
            &mut index,
            &mut workspace,
            &mut cache,
            &change("frame", HELLO_RID, ChangeAction::Delete),
            &[],
        );

        assert!(outcome.related);
        assert_eq!(
            outcome.repaint_boards,
            BTreeSet::from(["main.board.json".to_string(), "side.board.json".to_string()])
        );
        // The frame is gone from the workspace and the project list.
        assert!(
            workspace
                .frames
                .iter()
                .all(|(key, _)| key != "hello.frame.json")
        );
        assert_eq!(
            workspace.project.as_ref().and_then(|p| p.frames.clone()),
            Some(vec!["list.frame.json".to_string()])
        );
        // Its placements are removed from both boards; p2 remains.
        let main = &workspace.boards[0].1;
        assert_eq!(main.frames.len(), 1);
        assert_eq!(main.frames[0].id, "p2");
        assert!(workspace.boards[1].1.frames.is_empty());
        // Index and cache entries are gone.
        assert!(!index.knows_record("frame", HELLO_RID));
        assert!(!index.knows_record("places", E1_RID));
        assert!(!index.knows_record("places", E3_RID));
        assert!(index.knows_record("places", E2_RID));
        assert_eq!(cache.geometry_len(), 1, "only p2's geometry remains");
        assert!(cache.geometry(E2_RID).is_some());
        // The later edge Delete events of the engine cascade no-op.
        let late = apply_change(
            &mut index,
            &mut workspace,
            &mut cache,
            &change("places", E1_RID, ChangeAction::Delete),
            &[],
        );
        assert!(!late.related, "cascade edge delete after frame delete");
    }

    // -- Apply: places edges ---------------------------------------------------

    #[test]
    fn edge_event_invalidates_exactly_one_placement() {
        let mut index = fixture_index();
        let mut workspace = fixture_workspace();
        let mut cache = filled_cache();

        // p1 moves from (0,0) to (40,40).
        let outcome = apply_change(
            &mut index,
            &mut workspace,
            &mut cache,
            &change("places", E1_RID, ChangeAction::Update),
            &[Fetched::PlaceEdge {
                rid: rid(E1_RID),
                edge: Some(edge_record(E1_RID, MAIN_RID, HELLO_RID, "p1", 40, 40)),
            }],
        );

        assert!(outcome.related);
        assert_eq!(
            outcome.repaint_boards,
            BTreeSet::from(["main.board.json".to_string()])
        );
        assert!(cache.geometry(E1_RID).is_none(), "p1 invalidated");
        assert!(cache.geometry(E2_RID).is_some(), "p2 untouched");
        assert!(cache.geometry(E3_RID).is_some(), "p3 untouched");
        assert_eq!(cache.geometry_len(), 2);
        // The plan built for p1 is invalidated; the list frame's stays.
        assert!(cache.plan_edge(HELLO_RID).is_none());
        assert_eq!(cache.plan_edge(LIST_RID), Some(E2_RID));
        // The placement moved in the workspace; the other placements are
        // untouched.
        let main = &workspace.boards[0].1;
        assert_eq!(main.frames[0].id, "p1");
        assert_eq!(main.frames[0].position, Position { x: 40, y: 40 });
        assert_eq!(main.frames[1].position, Position { x: 100, y: 0 });
    }

    #[test]
    fn edge_create_adds_the_placement_and_registers_the_mapping() {
        let mut index = fixture_index();
        let mut workspace = fixture_workspace();
        let mut cache = filled_cache();

        let outcome = apply_change(
            &mut index,
            &mut workspace,
            &mut cache,
            &change("places", "places:e4", ChangeAction::Create),
            &[Fetched::PlaceEdge {
                rid: rid("places:e4"),
                edge: Some(edge_record("places:e4", SIDE_RID, LIST_RID, "p4", 5, 5)),
            }],
        );

        assert!(outcome.related);
        assert_eq!(
            outcome.repaint_boards,
            BTreeSet::from(["side.board.json".to_string()])
        );
        // The new placement is inserted in edge-name order on the side board.
        let side = &workspace.boards[1].1;
        let ids: Vec<&str> = side.frames.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, vec!["p3", "p4"]);
        assert_eq!(side.frames[1].frame, "list.frame.json");
        // The index maps the new edge both ways.
        assert_eq!(index.edge_rid("side.board.json", "p4"), Some("places:e4"));
        assert_eq!(
            index.edge("places:e4").map(|loc| loc.frame_rid.as_str()),
            Some(LIST_RID)
        );
        // Nothing else was invalidated.
        assert_eq!(cache.geometry_len(), 3);
    }

    #[test]
    fn edge_delete_removes_exactly_that_placement() {
        let mut index = fixture_index();
        let mut workspace = fixture_workspace();
        let mut cache = filled_cache();

        let outcome = apply_change(
            &mut index,
            &mut workspace,
            &mut cache,
            &change("places", E2_RID, ChangeAction::Delete),
            &[],
        );

        assert!(outcome.related);
        assert_eq!(
            outcome.repaint_boards,
            BTreeSet::from(["main.board.json".to_string()])
        );
        let main = &workspace.boards[0].1;
        assert_eq!(main.frames.len(), 1);
        assert_eq!(main.frames[0].id, "p1");
        assert!(!index.knows_record("places", E2_RID));
        assert!(cache.geometry(E2_RID).is_none());
        assert!(cache.geometry(E1_RID).is_some());
        assert!(cache.geometry(E3_RID).is_some());
    }

    // -- Apply: themes ---------------------------------------------------------

    #[test]
    fn theme_event_invalidates_referencing_frames_plans_only() {
        let mut index = fixture_index();
        let mut workspace = fixture_workspace();
        let mut cache = filled_cache();

        let outcome = apply_change(
            &mut index,
            &mut workspace,
            &mut cache,
            &change("theme", THEME_RID, ChangeAction::Update),
            &[Fetched::Theme {
                rid: rid(THEME_RID),
                theme: Some(theme("brand", "light")),
            }],
        );

        assert!(outcome.related);
        assert!(outcome.themes_changed);
        // Both frames reference brand/light, so both boards repaint…
        assert_eq!(
            outcome.repaint_boards,
            BTreeSet::from(["main.board.json".to_string(), "side.board.json".to_string()])
        );
        // …but geometry does not depend on themes: nothing is invalidated.
        assert_eq!(cache.geometry_len(), 3);
        // Both frames' plans are invalidated.
        assert_eq!(cache.plans_len(), 0);
    }

    #[test]
    fn theme_event_with_a_mode_override_affects_only_the_overriding_placement() {
        let mut workspace = fixture_workspace();
        // p2 overrides the mode to "dark"; a second theme document exists.
        workspace.boards[0].1.frames[1].mode = Some("dark".to_string());
        workspace.themes.push(theme("brand", "dark"));
        let mut records = fixture_records();
        records
            .themes
            .push((rid("theme:brand2"), "brand".to_string(), "dark".to_string()));
        let mut index = RecordIndex::from_records(&records);
        let mut cache = filled_cache();

        // The dark theme changes: only p2's board repaints, and only the
        // list frame's plan is invalidated (p2's effective ref is dark).
        let outcome = apply_change(
            &mut index,
            &mut workspace,
            &mut cache,
            &change("theme", "theme:brand2", ChangeAction::Update),
            &[Fetched::Theme {
                rid: rid("theme:brand2"),
                theme: Some(theme("brand", "dark")),
            }],
        );

        assert!(outcome.related);
        assert_eq!(
            outcome.repaint_boards,
            BTreeSet::from(["main.board.json".to_string()])
        );
        assert_eq!(cache.plan_edge(LIST_RID), None, "list plan invalidated");
        assert_eq!(
            cache.plan_edge(HELLO_RID),
            Some(E1_RID),
            "hello plan untouched"
        );
        assert_eq!(cache.geometry_len(), 3, "geometry untouched");
    }

    // -- Apply: boards ---------------------------------------------------------

    #[test]
    fn board_event_replaces_the_board_and_resyncs_its_edges() {
        let mut index = fixture_index();
        let mut workspace = fixture_workspace();
        let mut cache = filled_cache();

        // The board re-read carries a renamed title and only one edge (p2
        // was unrelateed; p1 moved to (7,7)).
        let mut updated = board(
            "main",
            "app",
            vec![placement("p1", "hello.frame.json", 7, 7)],
        );
        updated.meta.title = Some("Main v2".to_string());
        let outcome = apply_change(
            &mut index,
            &mut workspace,
            &mut cache,
            &change("board", MAIN_RID, ChangeAction::Update),
            &[
                Fetched::Board {
                    rid: rid(MAIN_RID),
                    board: Some(updated),
                },
                Fetched::BoardPlaces {
                    rid: rid(MAIN_RID),
                    rows: vec![serde_json::json!({
                        "id": E1_RID,
                        "name": "p1",
                        "out": HELLO_RID,
                    })],
                },
            ],
        );

        assert!(outcome.related);
        assert!(outcome.chrome_changed);
        assert_eq!(
            outcome.repaint_boards,
            BTreeSet::from(["main.board.json".to_string()])
        );
        let main = &workspace.boards[0].1;
        assert_eq!(main.meta.title, Some("Main v2".to_string()));
        assert_eq!(main.frames.len(), 1, "placements rebuilt from the re-read");
        assert_eq!(main.frames[0].position, Position { x: 7, y: 7 });
        // The stale p2 mapping is gone; p1's is registered; the side
        // board's edges are untouched.
        assert!(!index.knows_record("places", E2_RID));
        assert_eq!(index.edge_rid("main.board.json", "p1"), Some(E1_RID));
        assert!(index.knows_record("places", E3_RID));
        // Both of the board's geometry entries were invalidated
        // (conservative), the side board's remains.
        assert!(cache.geometry(E1_RID).is_none());
        assert!(cache.geometry(E2_RID).is_none());
        assert!(cache.geometry(E3_RID).is_some());
    }

    #[test]
    fn board_delete_removes_the_board_and_its_edges() {
        let mut index = fixture_index();
        let mut workspace = fixture_workspace();
        let mut cache = filled_cache();

        let outcome = apply_change(
            &mut index,
            &mut workspace,
            &mut cache,
            &change("board", SIDE_RID, ChangeAction::Delete),
            &[],
        );

        assert!(outcome.related);
        assert!(outcome.chrome_changed);
        assert!(outcome.repaint_boards.is_empty(), "the board is gone");
        assert_eq!(workspace.boards.len(), 1);
        assert_eq!(
            workspace.project.as_ref().map(|p| p.boards.clone()),
            Some(vec!["main.board.json".to_string()])
        );
        assert!(!index.knows_record("board", SIDE_RID));
        assert!(!index.knows_record("places", E3_RID));
        assert!(cache.geometry(E3_RID).is_none());
        assert!(cache.geometry(E1_RID).is_some());
    }

    #[test]
    fn board_create_appends_a_tab() {
        let mut index = fixture_index();
        let mut workspace = fixture_workspace();
        let mut cache = filled_cache();

        let outcome = apply_change(
            &mut index,
            &mut workspace,
            &mut cache,
            &change("board", "board:extra1", ChangeAction::Create),
            &[
                Fetched::Board {
                    rid: rid("board:extra1"),
                    board: Some(board("extra", "app", vec![])),
                },
                Fetched::BoardPlaces {
                    rid: rid("board:extra1"),
                    rows: vec![],
                },
            ],
        );

        assert!(outcome.related);
        assert!(outcome.chrome_changed);
        assert_eq!(workspace.boards.len(), 3);
        assert_eq!(workspace.boards[2].0, "extra.board.json");
        assert_eq!(
            workspace.project.as_ref().map(|p| p.boards.clone()),
            Some(vec![
                "main.board.json".to_string(),
                "side.board.json".to_string(),
                "extra.board.json".to_string()
            ])
        );
        assert_eq!(index.board_key("board:extra1"), Some("extra.board.json"));
    }

    // -- Apply: project and components -----------------------------------------

    #[test]
    fn project_delete_marks_the_project_deleted() {
        let mut index = fixture_index();
        let mut workspace = fixture_workspace();
        let mut cache = filled_cache();

        let outcome = apply_change(
            &mut index,
            &mut workspace,
            &mut cache,
            &change("project", PROJECT_RID, ChangeAction::Delete),
            &[],
        );
        assert!(outcome.related);
        assert!(outcome.project_deleted);
        assert!(outcome.chrome_changed);

        // Another project's event is unrelated.
        let outcome = apply_change(
            &mut index,
            &mut workspace,
            &mut cache,
            &change("project", "project:other1", ChangeAction::Update),
            &[],
        );
        assert!(!outcome.related);
    }

    #[test]
    fn component_event_invalidates_all_plans_but_no_geometry() {
        let mut index = fixture_index();
        index.register_component(rid("component:btn1"), "btn".to_string());
        let mut workspace = fixture_workspace();
        let mut cache = filled_cache();

        let component: Component = serde_json::from_str(
            r#"{"title":"Button","props_schema":{"label":"string"},"root":{"id":"self","type":"button"}}"#,
        )
        .unwrap();
        let outcome = apply_change(
            &mut index,
            &mut workspace,
            &mut cache,
            &change("component", "component:btn1", ChangeAction::Update),
            &[Fetched::Component {
                rid: rid("component:btn1"),
                name: "btn".to_string(),
                component: Some(component.clone()),
            }],
        );

        assert!(outcome.related);
        assert_eq!(cache.plans_len(), 0, "all plans invalidated");
        assert_eq!(cache.geometry_len(), 3, "geometry untouched");
        assert_eq!(
            outcome.repaint_boards,
            BTreeSet::from(["main.board.json".to_string(), "side.board.json".to_string()])
        );
        // The component landed in the reconstructed registry at the
        // conventional key.
        assert_eq!(workspace.registries.len(), 1);
        assert_eq!(workspace.registries[0].0, EXPORTED_REGISTRY_FILE);
        assert_eq!(
            workspace.registries[0].1.components.get("btn"),
            Some(&component)
        );
    }

    // -- Cache ------------------------------------------------------------------

    #[test]
    fn cache_entries_are_keyed_by_record_id_and_invalidated_precisely() {
        let mut cache = RenderCache::new();
        cache.put_geometry(
            E1_RID.to_string(),
            CachedGeometry {
                board_key: "main.board.json".to_string(),
                placement_id: "p1".to_string(),
                rect: CachedRect {
                    x: 1.0,
                    y: 2.0,
                    w: 3.0,
                    h: 4.0,
                    label: "p1".to_string(),
                    resolved: true,
                },
            },
        );
        assert_eq!(cache.geometry(E1_RID).unwrap().rect.x, 1.0);
        assert!(cache.geometry(E2_RID).is_none());

        // Plan validity is per (frame, edge): another edge of the same
        // frame misses.
        cache.put_plan(HELLO_RID.to_string(), E1_RID.to_string());
        assert!(cache.plan_matches(HELLO_RID, E1_RID));
        assert!(!cache.plan_matches(HELLO_RID, E3_RID));
        assert!(!cache.plan_matches(LIST_RID, E1_RID));

        assert!(cache.invalidate_geometry(E1_RID));
        assert!(!cache.invalidate_geometry(E1_RID), "second invalidation");
        assert!(cache.invalidate_plan(HELLO_RID));
        assert_eq!(cache.geometry_len(), 0);
        assert_eq!(cache.plans_len(), 0);
    }
    // -- Integration: the full path without a window ---------------------------

    use std::time::Duration;

    use crate::loader::load_project;
    use crate::storage::Store;
    use crate::storage::live::LiveHub;

    /// The wait window for a live event (delivery crosses several tasks).
    const WAIT: Duration = Duration::from_secs(5);
    /// The quiet window that ends a drain (a save can emit several events).
    const QUIET: Duration = Duration::from_millis(300);

    fn example_dir(name: &str) -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("examples")
            .join(name)
    }

    /// The open project state of the hello_tabs fixture: ingest, then open
    /// from the DB exactly like the canvas open flow (load_workspace +
    /// record_index), with a render cache pre-filled like a first render.
    async fn open_fixture_project() -> (
        tempfile::TempDir,
        Store,
        Workspace,
        RecordIndex,
        RenderCache,
    ) {
        let ws = load_project(&example_dir("hello_tabs_proto")).expect("load fixture");
        let store_dir = tempfile::tempdir().unwrap();
        let store = Store::open(store_dir.path()).await.expect("open store");
        store.ingest_workspace(&ws).await.expect("ingest");
        let workspace = store
            .load_workspace("hello-tabs")
            .await
            .expect("load workspace");
        let records = store
            .record_index("hello-tabs")
            .await
            .expect("record index");
        let index = RecordIndex::from_records(&records);
        let mut cache = RenderCache::new();
        for edge in &records.placements {
            let board_key = index
                .board_key(&edge.board.to_sql())
                .expect("edge board is indexed")
                .to_string();
            let placement_id = edge
                .edge
                .get("name")
                .and_then(Json::as_str)
                .expect("edge name")
                .to_string();
            cache.put_geometry(
                edge.id.to_sql(),
                CachedGeometry {
                    board_key,
                    placement_id,
                    rect: CachedRect {
                        x: 0.0,
                        y: 0.0,
                        w: 1.0,
                        h: 1.0,
                        label: String::new(),
                        resolved: true,
                    },
                },
            );
        }
        for (frame_rid, _) in &records.frames {
            // Each frame's plan was built for its first incoming edge.
            let edge_rid = records
                .placements
                .iter()
                .find(|edge| edge.frame == *frame_rid)
                .map(|edge| edge.id.to_sql())
                .expect("frame has an incoming edge");
            cache.put_plan(frame_rid.to_sql(), edge_rid);
        }
        (store_dir, store, workspace, index, cache)
    }

    /// Deliver one event through the update path exactly like the canvas
    /// bridge does (src/canvas/live_bridge.rs): resolve the ownership of an
    /// unknown Create, plan, fetch the rereads, apply.
    async fn deliver(
        store: &Store,
        change: &Change,
        index: &mut RecordIndex,
        workspace: &mut Workspace,
        cache: &mut RenderCache,
    ) -> Outcome {
        let known = index.knows_record(change.table, &change.record_id);
        let create = if change.action == ChangeAction::Create && !known {
            let record = RecordId::parse_simple(&change.record_id).expect("parse record id");
            store
                .record_owner(change.table, &record)
                .await
                .expect("record owner")
                .map(|(owner, name)| CreateInfo { owner, name })
        } else {
            None
        };
        let plan = plan_change(index, change, create.as_ref());
        if !plan.related {
            return Outcome::default();
        }
        let fetched = fetch_rereads(store, &plan.rereads)
            .await
            .expect("fetch rereads");
        apply_change(index, workspace, cache, change, &fetched)
    }

    /// The next live event within [`WAIT`].
    async fn next_event(rx: &mut tokio::sync::broadcast::Receiver<Change>) -> Change {
        tokio::time::timeout(WAIT, rx.recv())
            .await
            .expect("timed out waiting for a live event")
            .expect("the channel closed")
    }

    /// Drain every further event within the quiet window, applying each.
    async fn drain(
        store: &Store,
        rx: &mut tokio::sync::broadcast::Receiver<Change>,
        index: &mut RecordIndex,
        workspace: &mut Workspace,
        cache: &mut RenderCache,
    ) {
        while let Ok(Ok(change)) = tokio::time::timeout(QUIET, rx.recv()).await {
            deliver(store, &change, index, workspace, cache).await;
        }
    }

    /// The full path without a window: ingest a fixture, open the state
    /// from the DB, perform a frame save through the CRUD layer (the
    /// "agent write"), deliver the resulting live event through the update
    /// path, and assert only the affected state changed.
    #[tokio::test(flavor = "multi_thread")]
    async fn agent_frame_write_repaints_exactly_its_placements() {
        let (_dir, store, mut workspace, mut index, mut cache) = open_fixture_project().await;
        let hub = LiveHub::new(&store);
        let mut frame_rx = hub.subscribe("frame").await.expect("subscribe frame");

        // The hello frame is placed on the hello board only (two edges);
        // the list frame on the list board (two edges).
        let hello_rid =
            RecordId::parse_simple(index.frame_rid("hello.frame.json").expect("hello indexed"))
                .expect("parse");
        let list_rid =
            RecordId::parse_simple(index.frame_rid("list.frame.json").expect("list indexed"))
                .expect("parse");
        let hello_edges: Vec<String> = index.edges_of_board("hello.board.json");
        let list_edges: Vec<String> = index.edges_of_board("list.board.json");
        assert_eq!(hello_edges.len(), 2);
        assert_eq!(list_edges.len(), 2);
        assert_eq!(cache.geometry_len(), 4, "a first render cached everything");

        // The "agent write": a frame save through the CRUD layer.
        let mut updated = store
            .get_frame_by_record_id(&hello_rid)
            .await
            .expect("get frame")
            .expect("frame exists");
        updated.title = Some("Hello v2".to_string());
        store
            .save_frame("hello-tabs", &updated)
            .await
            .expect("agent write");

        // The live event arrives and delivers through the update path.
        let change = next_event(&mut frame_rx).await;
        assert_eq!(change.table, "frame");
        assert_eq!(change.record_id, hello_rid.to_sql());
        let outcome = deliver(&store, &change, &mut index, &mut workspace, &mut cache).await;
        assert!(outcome.related);
        // Exactly the board placing the hello frame repaints.
        assert_eq!(
            outcome.repaint_boards,
            BTreeSet::from(["hello.board.json".to_string()])
        );
        // Exactly the hello frame's placements lost their geometry.
        for edge_rid in &hello_edges {
            assert!(cache.geometry(edge_rid).is_none(), "{edge_rid} invalidated");
        }
        for edge_rid in &list_edges {
            assert!(cache.geometry(edge_rid).is_some(), "{edge_rid} untouched");
        }
        assert_eq!(cache.geometry_len(), 2);
        // The hello frame's plan is invalidated; the list frame's stays.
        assert!(cache.plan_edge(&hello_rid.to_sql()).is_none());
        assert!(cache.plan_edge(&list_rid.to_sql()).is_some());
        // The workspace frame changed; the other frame is untouched.
        let hello = &workspace
            .frames
            .iter()
            .find(|(key, _)| key == "hello.frame.json")
            .expect("hello frame")
            .1;
        assert_eq!(hello.title, Some("Hello v2".to_string()));
        let list_before = workspace
            .frames
            .iter()
            .find(|(key, _)| key == "list.frame.json")
            .expect("list frame")
            .1
            .clone();

        // A save can emit more than one event (the CRUD layer writes the
        // content and the storage timestamp in two statements): drain and
        // apply any duplicates — the update path is idempotent.
        drain(
            &store,
            &mut frame_rx,
            &mut index,
            &mut workspace,
            &mut cache,
        )
        .await;
        assert_eq!(
            workspace
                .frames
                .iter()
                .find(|(key, _)| key == "list.frame.json")
                .expect("list frame")
                .1,
            list_before,
            "the unrelated frame is untouched after the drain"
        );

        // An event of ANOTHER project in the same store is unrelated and
        // invalidates nothing.
        let other = crate::document::Document::from_json(
            r#"{"Project":{"schema_version":"1.0.0","meta":{"id":"other","name":"Other","author":"a","created":"2026-12-21","updated":"2026-12-21"},"defaults":{"theme":"brand","mode":"light"},"boards":[]}}"#,
        )
        .unwrap();
        let crate::document::Document::Project(other_project) = other else {
            panic!("expected Project")
        };
        store
            .save_project(&other_project, vec![])
            .await
            .expect("other project");
        store
            .save_theme("other", &theme("brand", "light"))
            .await
            .expect("other theme");
        let other_frame = store
            .save_frame("other", &frame("other-frame", "brand", "light"))
            .await
            .expect("other frame");
        let change = next_event(&mut frame_rx).await;
        assert_eq!(change.record_id, other_frame.to_sql());
        let cache_before = cache.clone();
        let outcome = deliver(&store, &change, &mut index, &mut workspace, &mut cache).await;
        assert!(!outcome.related, "another project's frame is unrelated");
        assert_eq!(cache, cache_before, "nothing was invalidated");

        hub.close().await.expect("close hub");
        store.close().await.expect("close store");
    }

    /// The full path for a placement write: `relate_place` re-relates
    /// (DELETE + RELATE), so the old edge's Delete and the new edge's
    /// Create arrive — and the update path moves exactly that placement.
    #[tokio::test(flavor = "multi_thread")]
    async fn agent_placement_write_moves_exactly_that_placement() {
        let (_dir, store, mut workspace, mut index, mut cache) = open_fixture_project().await;
        let hub = LiveHub::new(&store);
        let mut places_rx = hub.subscribe("places").await.expect("subscribe places");

        let board_rid =
            RecordId::parse_simple(index.board_rid("hello.board.json").expect("board indexed"))
                .expect("parse");
        let frame_rid =
            RecordId::parse_simple(index.frame_rid("hello.frame.json").expect("frame indexed"))
                .expect("parse");
        let mut moved = workspace
            .boards
            .iter()
            .find(|(key, _)| key == "hello.board.json")
            .expect("hello board")
            .1
            .frames
            .iter()
            .find(|placement| placement.id == "hello-mobile")
            .expect("hello-mobile placement")
            .clone();
        moved.position = Position { x: 42, y: 42 };
        let old_edge_rid = index
            .edge_rid("hello.board.json", "hello-mobile")
            .expect("edge indexed")
            .to_string();

        // The "agent write" through the CRUD layer.
        store
            .relate_place(&board_rid, &frame_rid, &moved)
            .await
            .expect("agent write");

        // Two events arrive: the old edge's Delete, the new edge's Create.
        let first = next_event(&mut places_rx).await;
        let second = next_event(&mut places_rx).await;
        assert_eq!(first.action, ChangeAction::Delete);
        assert_eq!(first.record_id, old_edge_rid);
        assert_eq!(second.action, ChangeAction::Create);
        assert_ne!(
            second.record_id, old_edge_rid,
            "re-relating mints a new edge id"
        );
        for change in [&first, &second] {
            let outcome = deliver(&store, change, &mut index, &mut workspace, &mut cache).await;
            assert!(outcome.related, "{change:?} is related");
            assert_eq!(
                outcome.repaint_boards,
                BTreeSet::from(["hello.board.json".to_string()])
            );
        }
        drain(
            &store,
            &mut places_rx,
            &mut index,
            &mut workspace,
            &mut cache,
        )
        .await;

        // Exactly that placement moved; the others are untouched.
        let board = &workspace
            .boards
            .iter()
            .find(|(key, _)| key == "hello.board.json")
            .expect("hello board")
            .1;
        let placement = board
            .frames
            .iter()
            .find(|placement| placement.id == "hello-mobile")
            .expect("hello-mobile still placed");
        assert_eq!(placement.position, Position { x: 42, y: 42 });
        let other = board
            .frames
            .iter()
            .find(|placement| placement.id == "hello-watch")
            .expect("hello-watch untouched");
        assert_ne!(other.position, Position { x: 42, y: 42 });
        // The index maps the new edge; the old one is gone.
        assert!(!index.knows_record("places", &old_edge_rid));
        let new_edge_rid = index
            .edge_rid("hello.board.json", "hello-mobile")
            .expect("new edge indexed");
        assert_eq!(new_edge_rid, second.record_id);

        hub.close().await.expect("close hub");
        store.close().await.expect("close store");
    }
}
