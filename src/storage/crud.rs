//! CRUD layer, ingest and export for the embedded store
//! (docs/ir-project.md section 8).
//!
//! This module is the persistence half of the storage mapping: [`mapping`]
//! converts IR documents to and from record bodies (plain `serde_json`
//! objects with record links left as short references), and this module
//! resolves those short references to generated record ids, writes the
//! records in transactions, appends revision snapshots, and rebuilds the
//! file forms on export. It also rebuilds the in-memory [`Workspace`]
//! straight from the records ([`Store::load_workspace`] — the inverse of
//! ingest, without writing files) and exposes the reverse placement lookup
//! ([`Store::list_placements_for_frame`]) plus record-id getters, the
//! storage-side read APIs the canvas consumes (Phase 3b-1).
//!
//! ## Runtime pattern
//!
//! Same as [`Store`]: the store owns the tokio runtime the engine's
//! background tasks live on, and every operation here is a plain `async`
//! method that awaits engine requests on the caller's runtime — no
//! `block_on`, no nested runtime. Multi-record writes run in an explicit
//! transaction ([`Transaction`]) so a save and its revision snapshot commit
//! or roll back together.
//!
//! ## Transactions and revisions
//!
//! Every save is one transaction: the document record is written (upserted
//! through its unique index, so a second ingest updates rather than
//! duplicates) and a `revision` row holding the full inner content is
//! appended in the same transaction, with `version` monotonic per document
//! (docs/ir-project.md section 8 "History"). The circular project↔board
//! reference is handled inside the ingest transaction: the project record is
//! written first, boards are created with their `parent` link, then
//! `project.boards` is set to the ordered board links — the deliberate dual
//! encoding is written in one transaction.
//!
//! ## Ingest order
//!
//! The order respects the schema's `ASSERT record::exists` constraints:
//! project → themes → boards → frames → places edges → components →
//! design_system → assets. Frames come after themes because `frame.theme` is
//! a hardened link (`ASSERT record::exists` + `ON DELETE REJECT`); places
//! edges come after both endpoints exist (`places` is `ENFORCED`).
//!
//! ## Open points (docs/ir-project.md section 8)
//!
//! - Source-path preservation: export writes the flatten convention
//!   (`<name>.frame.json`, …); original workspace paths and the
//!   frames/themes list order are normalized (name-sorted), not preserved.
//!
//! ## Decided conventions (recorded in docs/, implemented here)
//!
//! - Component registry export (docs/ir-project.md section 6 "Export
//!   convention (decided)", section 8 "Export mapping"): ingest splits each
//!   registry file into one `component` record per map entry; export
//!   rebuilds ONE `ComponentRegistry` document per project from the
//!   project's component records, written to the fixed conventional
//!   `components/registry.json` with `components_dir: "components"` on the
//!   exported `project.json` (the loader discovers registries only through
//!   a `components_dir` scan). The original multi-file grouping is not
//!   preserved.
//! - Asset reference spelling (docs/ir-data-events.md section 4 "Reference
//!   spelling (decided)"): asset references are bare ids resolved by name
//!   through the project asset registry — the `asset:`-prefixed spelling is
//!   not used. Only asset registry *metadata* CRUD is implemented here; byte
//!   handling is future work.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde_json::{Value as Json, json};
use surrealdb::engine::any::Any;
use surrealdb::method::{Query, Transaction};
use surrealdb::types::{Object, RecordId, SurrealValue, Value as Sv};

use super::mapping::{self, Body};
use super::{StorageError, Store};
use crate::component::{Component, ComponentRegistry};
use crate::document::{
    Board, BoardMeta, DesignSystem, Document, Frame, ParentRef, Placement, Project,
    ProjectDefaults, ProjectMeta,
};
use crate::theme::Theme;
use crate::validate::{CURRENT_SCHEMA_VERSION, Workspace};
use crate::values::SchemaVersion;

// ---------------------------------------------------------------------------
// Errors and small helpers
// ---------------------------------------------------------------------------

fn err_query(source: surrealdb::Error) -> StorageError {
    StorageError::Query { source }
}

fn err_data(message: impl Into<String>) -> StorageError {
    StorageError::Data {
        message: message.into(),
    }
}

fn err_mapping(e: mapping::MappingError) -> StorageError {
    err_data(e.to_string())
}

/// Execute a bound query and take statement 0's rows.
async fn take0<T: SurrealValue>(q: Query<'_, Any>) -> Result<Vec<T>, StorageError> {
    let mut res = q.await.map_err(err_query)?.check().map_err(err_query)?;
    res.take(0).map_err(err_query)
}

/// Parse a record id from its SQL string form (`table:key`), the shape link
/// fields and `id` fields take when a row is read back as JSON.
fn parse_rid(s: &str) -> Result<RecordId, StorageError> {
    RecordId::parse_simple(s).map_err(|e| err_data(format!("invalid record id `{s}`: {e}")))
}

/// The record id of a row read back as JSON (its `id` field).
fn row_rid(row: &Json) -> Result<RecordId, StorageError> {
    let s = row
        .get("id")
        .and_then(Json::as_str)
        .ok_or_else(|| err_data("result row has no `id` field"))?;
    parse_rid(s)
}

/// The raw SQL string form of a row's `id` field. Used as a map key: it is
/// the same `to_sql()` form the link fields read back in, so a link string
/// matches the target row's id string exactly.
fn row_id_string(row: &Json) -> Result<String, StorageError> {
    row.get("id")
        .and_then(Json::as_str)
        .map(str::to_owned)
        .ok_or_else(|| err_data("result row has no `id` field"))
}

/// The raw SQL string form of a link field, for map lookups.
fn link_string(row: &Json, field: &str) -> Result<String, StorageError> {
    row.get(field)
        .and_then(Json::as_str)
        .map(str::to_owned)
        .ok_or_else(|| err_data(format!("row has no `{field}` record link")))
}

/// A row read back as JSON, as a mutable body.
fn row_body(row: &Json) -> Result<Body, StorageError> {
    row.as_object()
        .cloned()
        .ok_or_else(|| err_data("record row is not an object"))
}

/// The native field of a row read back as a `surrealdb::types::Value`.
fn sv_field<'a>(row: &'a Sv, field: &str) -> Option<&'a Sv> {
    match row {
        Sv::Object(o) => o.get(field),
        _ => None,
    }
}

/// The record id of a row read back natively (its `id` field).
fn sv_row_rid(row: &Sv) -> Result<RecordId, StorageError> {
    match sv_field(row, "id") {
        Some(Sv::RecordId(r)) => Ok(r.clone()),
        _ => Err(err_data("result row has no `id` record id")),
    }
}

// ---------------------------------------------------------------------------
// Content building
// ---------------------------------------------------------------------------

/// Build the full inner content object from a body's plain fields plus
/// resolved record links. A link replaces any short-reference placeholder
/// the body holds under the same field name.
fn build_content(body: &Body, links: &[(&str, RecordId)]) -> Object {
    let mut content = Object::new();
    for (field, value) in body {
        content.insert(field.as_str(), value.clone());
    }
    for (field, link) in links {
        content.insert(*field, link.clone());
    }
    content
}

/// Build the project content: the flattened body plus the ordered `boards`
/// array of board record links (order = menu order, semantic data).
fn build_project_content(body: &Body, boards: &[RecordId]) -> Object {
    let mut content = build_content(body, &[]);
    let links: Vec<Sv> = boards.iter().map(|r| Sv::RecordId(r.clone())).collect();
    content.insert("boards", Sv::Array(links.into()));
    content
}

// ---------------------------------------------------------------------------
// Empty-project creation (the shared UI/MCP creation path)
// ---------------------------------------------------------------------------

/// Derive a project short id (slug) from its display title: ASCII letters
/// and digits are kept (lowercased), every other run of characters becomes
/// one `-`, and leading/trailing separators are removed. A title with no
/// ASCII letters or digits has no usable short id and is rejected.
fn project_slug(title: &str) -> Result<String, StorageError> {
    let mut slug = String::new();
    let mut separator_pending = false;
    for ch in title.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            if separator_pending && !slug.is_empty() {
                slug.push('-');
            }
            separator_pending = false;
            slug.push(ch.to_ascii_lowercase());
        } else {
            separator_pending = true;
        }
    }
    if slug.is_empty() {
        return Err(err_data(
            "project title must contain at least one ASCII letter or digit",
        ));
    }
    Ok(slug)
}

/// The current UTC date in the IR meta `yyyy-mm-dd` form. `Datetime` is
/// already part of the store's public surrealdb API; no date dependency is
/// added for project creation.
fn today_ymd() -> String {
    surrealdb::types::Datetime::now()
        .into_inner()
        .format("%Y-%m-%d")
        .to_string()
}

/// Build the in-memory workspace of a new EMPTY project: the project root
/// plus one default empty board (`main`, display title `Main`). No frames,
/// themes, components, design system or assets are created.
///
/// `ProjectDefaults` and `ProjectMeta::author` are required by the IR struct
/// even though an empty project has no theme documents or user system yet.
/// Their placeholder values are deliberately not references to records:
/// validation does not resolve project defaults against loaded themes, and
/// rendering resolves themes from frames, of which there are none. The
/// placeholders are replaced when those features are added.
fn empty_project_workspace(name: &str, title: &str) -> Workspace {
    let today = today_ymd();
    let project = Project {
        schema_version: SchemaVersion(CURRENT_SCHEMA_VERSION.to_string()),
        meta: ProjectMeta {
            id: name.to_string(),
            name: title.to_string(),
            author: String::new(),
            created: today.clone(),
            updated: today,
        },
        defaults: ProjectDefaults {
            theme: "default".to_string(),
            mode: "light".to_string(),
        },
        boards: vec![mapping::board_file_name("main")],
        frames: None,
        themes: None,
        components_dir: None,
        design_system: None,
        assets_root: None,
    };
    let board = Board {
        schema_version: None,
        meta: BoardMeta {
            id: "main".to_string(),
            title: Some("Main".to_string()),
        },
        parent: ParentRef {
            project: name.to_string(),
        },
        layout: None,
        grid: None,
        frames: Vec::new(),
    };
    Workspace {
        project: Some(project),
        boards: vec![(mapping::board_file_name("main"), board)],
        ..Workspace::default()
    }
}

// ---------------------------------------------------------------------------
// Reference resolution (short reference -> record id), inside a transaction
// ---------------------------------------------------------------------------

/// Resolve a project name to its record id through the UNIQUE(name) index.
async fn resolve_project(tx: &Transaction<Any>, name: &str) -> Result<RecordId, StorageError> {
    let mut vars = Object::new();
    vars.insert("name", name);
    let rows: Vec<Json> = take0(
        tx.query("SELECT id FROM project WHERE name = $name")
            .bind(vars),
    )
    .await?;
    let row = rows
        .first()
        .ok_or_else(|| err_data(format!("project `{name}` not found")))?;
    row_rid(row)
}

/// Resolve a theme `(name, mode)` to its record id through the
/// UNIQUE(project, name, mode) index — how a frame's `ThemeRef` becomes a
/// record link.
async fn resolve_theme(
    tx: &Transaction<Any>,
    project: &RecordId,
    name: &str,
    mode: &str,
) -> Result<RecordId, StorageError> {
    let mut vars = Object::new();
    vars.insert("project", project.clone());
    vars.insert("name", name);
    vars.insert("mode", mode);
    let rows: Vec<Json> = take0(
        tx.query("SELECT id FROM theme WHERE project = $project AND name = $name AND mode = $mode")
            .bind(vars),
    )
    .await?;
    let row = rows.first().ok_or_else(|| {
        err_data(format!(
            "theme `{name}` mode `{mode}` not found in the project"
        ))
    })?;
    row_rid(row)
}

/// Resolve a project name to its record id on a plain read (no transaction).
/// Returns `None` when the project does not exist.
async fn resolve_project_read(
    db: &surrealdb::Surreal<Any>,
    name: &str,
) -> Result<Option<RecordId>, StorageError> {
    let mut vars = Object::new();
    vars.insert("name", name);
    let rows: Vec<Json> = take0(
        db.query("SELECT id FROM project WHERE name = $name")
            .bind(vars),
    )
    .await?;
    rows.first().map(row_rid).transpose()
}

/// Dereference a theme record link to its `{"name", "mode"}` short reference
/// on a plain read.
async fn deref_theme_read(db: &surrealdb::Surreal<Any>, link: &str) -> Result<Json, StorageError> {
    let mut vars = Object::new();
    vars.insert("id", parse_rid(link)?);
    let rows: Vec<Json> = take0(
        db.query("SELECT name, mode FROM theme WHERE id = $id")
            .bind(vars),
    )
    .await?;
    let row = rows
        .first()
        .ok_or_else(|| err_data(format!("theme link `{link}` dangles")))?;
    Ok(json!({ "name": row.get("name"), "mode": row.get("mode") }))
}

/// Read one row of `table` by a unique-key WHERE clause (plain read).
async fn read_one(
    db: &surrealdb::Surreal<Any>,
    table: &str,
    key_where: &str,
    key_vars: Object,
) -> Result<Option<Json>, StorageError> {
    let rows: Vec<Json> = take0(
        db.query(format!("SELECT * FROM {table} WHERE {key_where}"))
            .bind(key_vars),
    )
    .await?;
    Ok(rows.first().cloned())
}

/// The `name` field of a project record, read by record id on a plain read
/// (link dereferencing: a board's `parent` link back to the project short
/// name). Returns `None` when the record does not exist.
async fn project_name_read(
    db: &surrealdb::Surreal<Any>,
    rid: &RecordId,
) -> Result<Option<String>, StorageError> {
    let mut vars = Object::new();
    vars.insert("id", rid.clone());
    let rows: Vec<Json> = take0(
        db.query("SELECT name FROM project WHERE id = $id")
            .bind(vars),
    )
    .await?;
    Ok(rows
        .first()
        .and_then(|row| row.get("name"))
        .and_then(Json::as_str)
        .map(str::to_owned))
}

/// Delete the rows of `table` matching `key_where`, inside `tx`. Schema
/// referential actions apply: a delete blocked by `ON DELETE REJECT` (a
/// referenced theme) surfaces as an error; `ON DELETE CASCADE` ownership
/// links remove the children.
async fn delete_where(
    tx: &Transaction<Any>,
    table: &str,
    key_where: &str,
    key_vars: Object,
) -> Result<(), StorageError> {
    take0::<Json>(
        tx.query(format!("DELETE FROM {table} WHERE {key_where}"))
            .bind(key_vars),
    )
    .await?;
    Ok(())
}

/// Map record-id SQL string -> `name` field for a set of rows (link
/// dereferencing on read without per-link queries).
fn name_map(rows: &[Json]) -> Result<BTreeMap<String, String>, StorageError> {
    rows.iter()
        .map(|row| {
            let name = row
                .get("name")
                .and_then(Json::as_str)
                .ok_or_else(|| err_data("row has no `name` field"))?;
            Ok((row_id_string(row)?, name.to_string()))
        })
        .collect()
}

/// Reconstruct the IR project document from its record row (shared by
/// [`Store::get_project`] and [`Store::get_project_by_record_id`], Phase
/// 3b-2): meta re-nested, boards in array order as flatten file names,
/// frames/themes reconstructed name-sorted.
async fn project_from_row(
    db: &surrealdb::Surreal<Any>,
    row: &Json,
) -> Result<Project, StorageError> {
    let project_rid = row_rid(row)?;
    let board_rows = read_owned(db, "board", "parent", &project_rid).await?;
    let frame_rows = read_owned(db, "frame", "project", &project_rid).await?;
    let theme_rows = read_owned(db, "theme", "project", &project_rid).await?;
    let board_names = name_map(&board_rows)?;
    // boards in the stored array order (menu order)
    let boards: Vec<String> = row
        .get("boards")
        .and_then(Json::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Json::as_str)
                .filter_map(|link| board_names.get(link))
                .map(|n| mapping::board_file_name(n))
                .collect()
        })
        .unwrap_or_default();
    let mut frames: Vec<String> = frame_rows
        .iter()
        .filter_map(|r| r.get("name").and_then(Json::as_str))
        .map(mapping::frame_file_name)
        .collect();
    frames.sort();
    let mut themes: Vec<String> = theme_rows
        .iter()
        .map(|r| {
            let empty = String::new();
            let name = r.get("name").and_then(Json::as_str).unwrap_or(&empty);
            let mode = r.get("mode").and_then(Json::as_str).unwrap_or(&empty);
            let extends = r.get("extends").and_then(Json::as_str);
            mapping::theme_file_name(name, mode, extends)
        })
        .collect();
    themes.sort();
    let body = row_body(row)?;
    mapping::project_from_body(
        &body,
        boards,
        if frames.is_empty() {
            None
        } else {
            Some(frames)
        },
        if themes.is_empty() {
            None
        } else {
            Some(themes)
        },
    )
    .map_err(err_mapping)
}

// ---------------------------------------------------------------------------
// Write primitives (all inside a transaction)
// ---------------------------------------------------------------------------

/// Upsert one record through its unique index and return its record id.
///
/// `key_where`/`key_vars` locate an existing record (so a second ingest
/// updates rather than duplicates). The write is a full-content replace.
///
/// `storage_ts` selects storage-timestamp management, which applies only to
/// the document tables whose `created`/`updated` are storage metadata
/// (`option<datetime>`): an existing record's `created` is preserved
/// (CONTENT replace would otherwise drop it — the DEFAULT only applies on
/// CREATE) and `updated` is set to now on every save. The `project` table is
/// the exception: its `created`/`updated` are IR meta strings round-tripped
/// verbatim in the body, so it passes `false` and is left untouched.
async fn write_doc(
    tx: &Transaction<Any>,
    table: &str,
    key_where: &str,
    key_vars: Object,
    content: &Object,
    storage_ts: bool,
) -> Result<RecordId, StorageError> {
    // Read the existing row natively so a preserved `created` stays a
    // datetime (read as JSON it would come back as a string).
    let existing: Vec<Sv> = take0(
        tx.query(format!("SELECT id, created FROM {table} WHERE {key_where}"))
            .bind(key_vars),
    )
    .await?;

    let mut content = content.clone();
    let mut vars = Object::new();
    let id = match existing.first() {
        Some(row) => {
            let id = sv_row_rid(row)?;
            if storage_ts {
                if let Some(created) = sv_field(row, "created") {
                    content.insert("created", created.clone());
                }
            }
            vars.insert("id", id.clone());
            vars.insert("content", Sv::Object(content));
            take0::<Json>(tx.query("UPDATE $id CONTENT $content").bind(vars)).await?;
            id
        }
        None => {
            vars.insert("content", Sv::Object(content));
            let created: Vec<Json> = take0(
                tx.query(format!("CREATE {table} CONTENT $content"))
                    .bind(vars),
            )
            .await?;
            row_rid(
                created
                    .first()
                    .ok_or_else(|| err_data("CREATE returned no record"))?,
            )?
        }
    };
    if storage_ts {
        // `updated` is written by the application on every save.
        let mut set_vars = Object::new();
        set_vars.insert("id", id.clone());
        take0::<Json>(
            tx.query("UPDATE $id SET updated = time::now()")
                .bind(set_vars),
        )
        .await?;
    }
    Ok(id)
}

/// Append a `revision` row holding the full inner content of `doc`, with
/// `version` monotonic per document (max existing version + 1). Runs inside
/// the same transaction as the document write.
async fn append_revision(
    tx: &Transaction<Any>,
    doc: &RecordId,
    content: &Object,
    schema_version: Option<&str>,
) -> Result<(), StorageError> {
    let mut vars = Object::new();
    vars.insert("doc", doc.clone());
    let rows: Vec<Json> = take0(
        tx.query("SELECT version FROM revision WHERE doc = $doc ORDER BY version DESC LIMIT 1")
            .bind(vars),
    )
    .await?;
    let next = rows
        .first()
        .and_then(|r| r.get("version"))
        .and_then(Json::as_i64)
        .unwrap_or(0)
        + 1;

    let mut rev = Object::new();
    rev.insert("doc", doc.clone());
    rev.insert("version", next);
    rev.insert("snapshot", Sv::Object(content.clone()));
    if let Some(sv) = schema_version {
        rev.insert("schema_version", sv);
    }
    let mut vars = Object::new();
    vars.insert("rev", Sv::Object(rev));
    take0::<Json>(tx.query("CREATE revision CONTENT $rev").bind(vars)).await?;
    Ok(())
}

/// Upsert one document record (body + resolved links) and append its
/// revision snapshot, in the same transaction. Returns the record id.
#[allow(clippy::too_many_arguments)]
async fn upsert_doc(
    tx: &Transaction<Any>,
    table: &str,
    key_where: &str,
    key_vars: Object,
    body: &Body,
    links: &[(&str, RecordId)],
    schema_version: Option<&str>,
) -> Result<RecordId, StorageError> {
    let content = build_content(body, links);
    // upsert_doc serves the document tables whose created/updated are
    // storage metadata (all but project, which is written via write_doc
    // directly with storage_ts = false).
    let id = write_doc(tx, table, key_where, key_vars, &content, true).await?;
    append_revision(tx, &id, &content, schema_version).await?;
    Ok(id)
}

// ---------------------------------------------------------------------------
// Per-kind save helpers (inside a transaction)
// ---------------------------------------------------------------------------

async fn save_theme_tx(
    tx: &Transaction<Any>,
    project: &RecordId,
    theme: &Theme,
) -> Result<RecordId, StorageError> {
    let body = mapping::theme_to_body(theme);
    let links: [(&str, RecordId); 1] = [("project", project.clone())];
    let mut key_vars = Object::new();
    key_vars.insert("project", project.clone());
    key_vars.insert("name", theme.name.as_str());
    key_vars.insert("mode", theme.mode.as_str());
    upsert_doc(
        tx,
        "theme",
        "project = $project AND name = $name AND mode = $mode",
        key_vars,
        &body,
        &links,
        theme.schema_version.as_ref().map(|v| v.0.as_str()),
    )
    .await
}

async fn save_board_tx(
    tx: &Transaction<Any>,
    project: &RecordId,
    board: &Board,
) -> Result<RecordId, StorageError> {
    let body = mapping::board_to_body(board);
    let links: [(&str, RecordId); 1] = [("parent", project.clone())];
    let mut key_vars = Object::new();
    key_vars.insert("parent", project.clone());
    key_vars.insert("name", board.meta.id.as_str());
    upsert_doc(
        tx,
        "board",
        "parent = $parent AND name = $name",
        key_vars,
        &body,
        &links,
        board.schema_version.as_ref().map(|v| v.0.as_str()),
    )
    .await
}

async fn save_frame_tx(
    tx: &Transaction<Any>,
    project: &RecordId,
    frame: &Frame,
) -> Result<RecordId, StorageError> {
    let body = mapping::frame_to_body(frame);
    // The frame's ThemeRef {name, mode} resolves to a record link through
    // the UNIQUE(project, name, mode) index (ASSERT record::exists).
    let theme = resolve_theme(tx, project, &frame.theme.name, &frame.theme.mode).await?;
    let links: [(&str, RecordId); 2] = [("project", project.clone()), ("theme", theme)];
    let mut key_vars = Object::new();
    key_vars.insert("project", project.clone());
    key_vars.insert("name", frame.id.as_str());
    upsert_doc(
        tx,
        "frame",
        "project = $project AND name = $name",
        key_vars,
        &body,
        &links,
        frame.schema_version.as_ref().map(|v| v.0.as_str()),
    )
    .await
}

async fn save_component_tx(
    tx: &Transaction<Any>,
    project: &RecordId,
    name: &str,
    component: &Component,
    schema_version: Option<&SchemaVersion>,
) -> Result<RecordId, StorageError> {
    let body = mapping::component_to_body(name, component, schema_version);
    let links: [(&str, RecordId); 1] = [("project", project.clone())];
    let mut key_vars = Object::new();
    key_vars.insert("name", name);
    upsert_doc(
        tx,
        "component",
        "name = $name",
        key_vars,
        &body,
        &links,
        schema_version.map(|v| v.0.as_str()),
    )
    .await
}

async fn save_design_system_tx(
    tx: &Transaction<Any>,
    project: &RecordId,
    ds: &DesignSystem,
) -> Result<RecordId, StorageError> {
    let body = mapping::design_system_to_body(ds);
    let links: [(&str, RecordId); 1] = [("parent", project.clone())];
    let mut key_vars = Object::new();
    key_vars.insert("parent", project.clone());
    key_vars.insert("name", ds.meta.id.as_str());
    upsert_doc(
        tx,
        "design_system",
        "parent = $parent AND name = $name",
        key_vars,
        &body,
        &links,
        ds.schema_version.as_ref().map(|v| v.0.as_str()),
    )
    .await
}

/// Relate a board to a frame with the placement data, upserting by the
/// UNIQUE(in, name) edge index so a second ingest updates rather than
/// duplicates. Returns the edge record id.
///
/// A relation edge's endpoints (`in`/`out`) are set by RELATE and cannot be
/// combined with a CONTENT replace in one UPDATE, so the upsert is
/// DELETE-then-RELATE inside the transaction: any existing edge with this
/// (board, name) is removed and a fresh edge is related. The edge id is not
/// semantic — the placement `name` is — so re-relating is lossless.
async fn relate_place_tx(
    tx: &Transaction<Any>,
    board: &RecordId,
    frame: &RecordId,
    placement: &Placement,
) -> Result<RecordId, StorageError> {
    let edge = mapping::placement_to_edge(placement);
    let content = build_content(&edge, &[]);
    // Remove any existing edge with this (board, name) — a no-op on first
    // ingest, the update path on re-ingest.
    let mut del_vars = Object::new();
    del_vars.insert("board", board.clone());
    del_vars.insert("name", placement.id.as_str());
    take0::<Json>(
        tx.query("DELETE FROM places WHERE in = $board AND name = $name")
            .bind(del_vars),
    )
    .await?;
    let mut vars = Object::new();
    vars.insert("from", board.clone());
    vars.insert("to", frame.clone());
    vars.insert("content", Sv::Object(content));
    let created: Vec<Json> = take0(
        tx.query("RELATE $from->places->$to CONTENT $content")
            .bind(vars),
    )
    .await?;
    row_rid(
        created
            .first()
            .ok_or_else(|| err_data("RELATE returned no edge"))?,
    )
}

// ---------------------------------------------------------------------------
// Public CRUD surface
// ---------------------------------------------------------------------------

/// Asset registry metadata (docs/ir-project.md section 8). Registry metadata
/// only: asset bytes are deliberately not handled here. The reference
/// spelling is decided — bare ids resolved by name through the project asset
/// registry, no `asset:` prefix (docs/ir-data-events.md section 4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetRecord {
    /// Registry id (the `name` field; UNIQUE per project).
    pub name: String,
    /// `bitmap` or `svg` (schema-asserted).
    pub kind: String,
    /// sha256 hex of the file bytes (UNIQUE per project).
    pub hash: String,
    /// Optional MIME type.
    pub mime: Option<String>,
    /// Optional pixel width.
    pub width: Option<i64>,
    /// Optional pixel height.
    pub height: Option<i64>,
    /// Provenance only — never used for export.
    pub origin_path: Option<String>,
}

/// One row of [`Store::list_projects`]: a project the canvas project picker
/// can open (Phase 3b-1). Entries are ordered by `name`.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectEntry {
    /// The project record id (the form live-query events carry).
    pub id: RecordId,
    /// The project short id (the `name` field = `meta.id`) — the key the
    /// other read APIs take.
    pub name: String,
    /// The display title (the `title` field = `meta.name`).
    pub title: String,
}

/// One `places` edge pointing AT a frame — the reverse of
/// [`Store::list_places`]. Live-update affected-set resolution: a frame
/// change repaints every board that places it (Phase 3b-1).
#[derive(Debug, Clone, PartialEq)]
pub struct PlacementEdge {
    /// The board endpoint of the edge (the edge `in` link).
    pub board: RecordId,
    /// The edge data as read back: `id`, `name` (the placement short id),
    /// `position`, and the optional `viewport`/`mode`/`state`. The `in`
    /// link is broken out into [`PlacementEdge::board`].
    pub edge: Json,
}

/// One `places` edge read by its own record id — the affected placement of
/// a places live event (Phase 3b-2). Both endpoints are broken out; the
/// edge data keeps every other field (`id`, `name`, `position`, the
/// optional `viewport`/`mode`/`state`), so `mapping::placement_from_edge`
/// rebuilds the [`Placement`] from it exactly like the board reads do.
#[derive(Debug, Clone, PartialEq)]
pub struct PlacementEdgeRecord {
    /// The edge record id (the form live-query events carry).
    pub id: RecordId,
    /// The board endpoint (the edge `in` link).
    pub board: RecordId,
    /// The frame endpoint (the edge `out` link).
    pub frame: RecordId,
    /// The edge data as read back, minus the broken-out `in`/`out` links.
    pub edge: Json,
}

/// Build a [`PlacementEdgeRecord`] from a row carrying `id`, `in` and `out`.
fn placement_edge_record(row: &Json) -> Result<PlacementEdgeRecord, StorageError> {
    let board = parse_rid(&link_string(row, "in")?)?;
    let frame = parse_rid(&link_string(row, "out")?)?;
    let mut edge = row_body(row)?;
    edge.remove("in");
    edge.remove("out");
    Ok(PlacementEdgeRecord {
        id: row_rid(row)?,
        board,
        frame,
        edge: Json::Object(edge),
    })
}

/// The record-id index rows of one project — everything the canvas needs to
/// map live-event record ids to its in-memory workspace when the project
/// opens from the store (Phase 3b-2, [`Store::record_index`]).
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectRecords {
    /// The project record id.
    pub project: RecordId,
    /// The project short name (the `name` field).
    pub project_name: String,
    /// Board record ids with their short ids (`meta.id`).
    pub boards: Vec<(RecordId, String)>,
    /// Frame record ids with their short ids (`frame.id`).
    pub frames: Vec<(RecordId, String)>,
    /// Theme record ids with their `(name, mode)`.
    pub themes: Vec<(RecordId, String, String)>,
    /// Every places edge of the project's boards.
    pub placements: Vec<PlacementEdgeRecord>,
    /// Component record ids with their registry map keys (the `name` field).
    pub components: Vec<(RecordId, String)>,
}

/// Finish a transaction: commit when the work succeeded, roll back when it
/// failed. Takes the transaction by value after the work future (which
/// borrowed it) has completed, so no reference outlives the work.
async fn commit_or_cancel<T>(
    tx: Transaction<Any>,
    result: Result<T, StorageError>,
) -> Result<T, StorageError> {
    match result {
        Ok(value) => {
            tx.commit().await.map_err(err_query)?;
            Ok(value)
        }
        Err(e) => {
            let _ = tx.cancel().await;
            Err(e)
        }
    }
}

impl Store {
    /// Create a new EMPTY project from its display title and return its
    /// picker entry. This is the ONE creation path shared by the canvas
    /// "New Project" dialog and the MCP `create_project` tool.
    ///
    /// The short id is derived from the title by [`project_slug`]. The new
    /// workspace ([`empty_project_workspace`]) is written through the same
    /// transactional ingest orchestration as a loaded workspace, so the
    /// project record, its default `main` board, the dual project↔board
    /// links and both revision snapshots are identical in shape to an
    /// ingested project. Creation is NOT an upsert: an existing short id is
    /// rejected inside the same transaction rather than overwritten.
    pub async fn create_project(&self, title: &str) -> Result<ProjectEntry, StorageError> {
        let title = title.trim();
        let name = project_slug(title)?;
        let tx = self.db().clone().begin().await.map_err(err_query)?;
        let result = async {
            let mut vars = Object::new();
            vars.insert("name", name.as_str());
            let existing: Vec<Json> = take0(
                tx.query("SELECT id FROM project WHERE name = $name")
                    .bind(vars),
            )
            .await?;
            if existing.first().is_some() {
                return Err(err_data(format!("project `{name}` already exists")));
            }

            let workspace = empty_project_workspace(&name, title);
            ingest_workspace_tx(&tx, &workspace).await?;
            let id = resolve_project(&tx, &name).await?;
            Ok(ProjectEntry {
                id,
                name,
                title: title.to_string(),
            })
        }
        .await;
        commit_or_cancel(tx, result).await
    }

    /// Save a project (upsert by name) with its ordered board links, in one
    /// transaction with a revision snapshot. `boards` are the board record
    /// ids in menu order.
    pub async fn save_project(
        &self,
        project: &Project,
        boards: Vec<RecordId>,
    ) -> Result<RecordId, StorageError> {
        let tx = self.db().clone().begin().await.map_err(err_query)?;
        let result = async {
            let body = mapping::project_to_body(project);
            let content = build_project_content(&body, &boards);
            let mut key_vars = Object::new();
            key_vars.insert("name", project.meta.id.as_str());
            // project keeps IR-string created/updated: no storage timestamps.
            let id = write_doc(&tx, "project", "name = $name", key_vars, &content, false).await?;
            append_revision(&tx, &id, &content, Some(project.schema_version.0.as_str())).await?;
            Ok(id)
        }
        .await;
        commit_or_cancel(tx, result).await
    }

    /// Save a theme (upsert by project+name+mode) in one transaction.
    pub async fn save_theme(
        &self,
        project_name: &str,
        theme: &Theme,
    ) -> Result<RecordId, StorageError> {
        let tx = self.db().clone().begin().await.map_err(err_query)?;
        let result = async {
            let project = resolve_project(&tx, project_name).await?;
            save_theme_tx(&tx, &project, theme).await
        }
        .await;
        commit_or_cancel(tx, result).await
    }

    /// Save a board (upsert by parent+name) in one transaction. The board's
    /// `parent.project` names the owning project. Placements are written
    /// separately through [`Store::relate_place`].
    pub async fn save_board(&self, board: &Board) -> Result<RecordId, StorageError> {
        let tx = self.db().clone().begin().await.map_err(err_query)?;
        let result = async {
            let project = resolve_project(&tx, &board.parent.project).await?;
            save_board_tx(&tx, &project, board).await
        }
        .await;
        commit_or_cancel(tx, result).await
    }

    /// Save a frame (upsert by project+name) in one transaction, resolving
    /// its `theme` short reference to a record link.
    pub async fn save_frame(
        &self,
        project_name: &str,
        frame: &Frame,
    ) -> Result<RecordId, StorageError> {
        let tx = self.db().clone().begin().await.map_err(err_query)?;
        let result = async {
            let project = resolve_project(&tx, project_name).await?;
            save_frame_tx(&tx, &project, frame).await
        }
        .await;
        commit_or_cancel(tx, result).await
    }

    /// Save one component registry entry (upsert by name, application-wide)
    /// in one transaction.
    pub async fn save_component(
        &self,
        project_name: &str,
        name: &str,
        component: &Component,
        schema_version: Option<&SchemaVersion>,
    ) -> Result<RecordId, StorageError> {
        let tx = self.db().clone().begin().await.map_err(err_query)?;
        let result = async {
            let project = resolve_project(&tx, project_name).await?;
            save_component_tx(&tx, &project, name, component, schema_version).await
        }
        .await;
        commit_or_cancel(tx, result).await
    }

    /// Save a design system document (upsert by parent+name) in one
    /// transaction.
    pub async fn save_design_system(&self, ds: &DesignSystem) -> Result<RecordId, StorageError> {
        let tx = self.db().clone().begin().await.map_err(err_query)?;
        let result = async {
            let project = resolve_project(&tx, &ds.parent.project).await?;
            save_design_system_tx(&tx, &project, ds).await
        }
        .await;
        commit_or_cancel(tx, result).await
    }

    /// Save an asset registry metadata record (upsert by project+name) in
    /// one transaction. Metadata only — no byte handling.
    pub async fn save_asset(
        &self,
        project_name: &str,
        asset: &AssetRecord,
    ) -> Result<RecordId, StorageError> {
        let tx = self.db().clone().begin().await.map_err(err_query)?;
        let result = async {
            let project = resolve_project(&tx, project_name).await?;
            let mut body = Body::new();
            body.insert("name".into(), json!(asset.name));
            body.insert("kind".into(), json!(asset.kind));
            body.insert("hash".into(), json!(asset.hash));
            if let Some(mime) = &asset.mime {
                body.insert("mime".into(), json!(mime));
            }
            if let Some(width) = asset.width {
                body.insert("width".into(), json!(width));
            }
            if let Some(height) = asset.height {
                body.insert("height".into(), json!(height));
            }
            if let Some(origin) = &asset.origin_path {
                body.insert("origin_path".into(), json!(origin));
            }
            let links: [(&str, RecordId); 1] = [("project", project.clone())];
            let mut key_vars = Object::new();
            key_vars.insert("project", project.clone());
            key_vars.insert("name", asset.name.as_str());
            upsert_doc(
                &tx,
                "asset",
                "project = $project AND name = $name",
                key_vars,
                &body,
                &links,
                None,
            )
            .await
        }
        .await;
        commit_or_cancel(tx, result).await
    }

    /// Relate a board to a frame with the placement data (upsert by the
    /// edge's UNIQUE(in, name) index), in one transaction.
    pub async fn relate_place(
        &self,
        board: &RecordId,
        frame: &RecordId,
        placement: &Placement,
    ) -> Result<RecordId, StorageError> {
        let tx = self.db().clone().begin().await.map_err(err_query)?;
        let result = relate_place_tx(&tx, board, frame, placement).await;
        commit_or_cancel(tx, result).await
    }

    /// Remove a board's placement edge by name, in one transaction.
    pub async fn unrelate_place(
        &self,
        board: &RecordId,
        placement_name: &str,
    ) -> Result<(), StorageError> {
        let tx = self.db().clone().begin().await.map_err(err_query)?;
        let result = async {
            let mut vars = Object::new();
            vars.insert("board", board.clone());
            vars.insert("name", placement_name);
            take0::<Json>(
                tx.query("DELETE FROM places WHERE in = $board AND name = $name")
                    .bind(vars),
            )
            .await?;
            Ok(())
        }
        .await;
        commit_or_cancel(tx, result).await
    }

    /// List a board's placement edges, emitted deterministically by edge
    /// name (placement order is not semantic). Each row carries the edge
    /// data and the `out` frame link (SQL string form).
    pub async fn list_places(&self, board: &RecordId) -> Result<Vec<Json>, StorageError> {
        let mut vars = Object::new();
        vars.insert("board", board.clone());
        take0(
            self.db()
                .query("SELECT id, name, position, viewport, mode, state, out FROM places WHERE in = $board ORDER BY name")
                .bind(vars),
        )
        .await
    }

    /// The revision rows of one document, oldest first.
    pub async fn list_revisions(&self, doc: &RecordId) -> Result<Vec<Json>, StorageError> {
        let mut vars = Object::new();
        vars.insert("doc", doc.clone());
        take0(
            self.db()
                .query("SELECT id, version, schema_version, created FROM revision WHERE doc = $doc ORDER BY version")
                .bind(vars),
        )
        .await
    }

    // -----------------------------------------------------------------------
    // Ingest (directory -> DB)
    // -----------------------------------------------------------------------

    /// Ingest a whole loaded workspace into the store in ONE transaction.
    ///
    /// Order respects the schema's `ASSERT record::exists` constraints:
    /// project → themes → boards → frames → places edges → components →
    /// design_system → assets. The circular project↔board reference is
    /// handled inside the transaction: the project is written first, boards
    /// are created with their `parent` link, then `project.boards` is set to
    /// the ordered board links (the dual encoding, one transaction).
    pub async fn ingest_workspace(&self, ws: &Workspace) -> Result<(), StorageError> {
        if ws.project.is_none() {
            return Err(err_data("workspace has no project document"));
        }
        let tx = self.db().clone().begin().await.map_err(err_query)?;
        let result = ingest_workspace_tx(&tx, ws).await;
        commit_or_cancel(tx, result).await
    }

    // -----------------------------------------------------------------------
    // Export (DB -> directory)
    // -----------------------------------------------------------------------

    /// Export a project (by name) to `target` as a flatten workspace, then
    /// verify by loading it with [`crate::loader::load_project`]. Returns
    /// the reloaded workspace.
    ///
    /// File forms are rebuilt per docs/ir-project.md section 8: root tags
    /// restored, short ids from the `name` fields, record links mapped back
    /// to short names/paths, placements from the `->places->frame` edges
    /// emitted deterministically by edge name, `project.boards` in array
    /// order. Source paths are NOT preserved (documented open point): files
    /// use the flatten convention and the frames/themes lists are
    /// reconstructed name-sorted. Component records rebuild ONE
    /// `ComponentRegistry` document per project at the fixed conventional
    /// `components/registry.json`, with `components_dir` set on the exported
    /// `project.json` so the loader scans it (the decided export convention,
    /// docs/ir-project.md section 6; the original multi-file grouping is not
    /// preserved).
    pub async fn export_project(
        &self,
        project_name: &str,
        target: &Path,
    ) -> Result<Workspace, StorageError> {
        export_project(self.db(), project_name, target).await
    }

    // -----------------------------------------------------------------------
    // Read (reconstruct the IR document from its record)
    // -----------------------------------------------------------------------

    /// Read a project by name, reconstructing the IR document (meta
    /// re-nested, boards in array order as flatten file names, frames/themes
    /// reconstructed name-sorted).
    pub async fn get_project(&self, name: &str) -> Result<Option<Project>, StorageError> {
        let db = self.db();
        let mut vars = Object::new();
        vars.insert("name", name);
        let Some(row) = read_one(db, "project", "name = $name", vars).await? else {
            return Ok(None);
        };
        Ok(Some(project_from_row(db, &row).await?))
    }

    /// Read a frame by project + short id, reconstructing the IR document
    /// (the theme link dereferenced to its `{name, mode}`).
    pub async fn get_frame(
        &self,
        project_name: &str,
        frame_id: &str,
    ) -> Result<Option<Frame>, StorageError> {
        let db = self.db();
        let Some(project) = resolve_project_read(db, project_name).await? else {
            return Ok(None);
        };
        let mut vars = Object::new();
        vars.insert("project", project);
        vars.insert("name", frame_id);
        let Some(row) = read_one(db, "frame", "project = $project AND name = $name", vars).await?
        else {
            return Ok(None);
        };
        let mut body = row_body(&row)?;
        let theme_link = link_string(&row, "theme")?;
        body.insert("theme".into(), deref_theme_read(db, &theme_link).await?);
        Ok(Some(mapping::frame_from_body(&body).map_err(err_mapping)?))
    }

    /// Read a board by project + short id, reconstructing the IR document
    /// with its placements rebuilt from the places edges (by edge name).
    pub async fn get_board(
        &self,
        project_name: &str,
        board_id: &str,
    ) -> Result<Option<Board>, StorageError> {
        let db = self.db();
        let Some(project) = resolve_project_read(db, project_name).await? else {
            return Ok(None);
        };
        let mut vars = Object::new();
        vars.insert("project", project.clone());
        vars.insert("name", board_id);
        let Some(row) = read_one(db, "board", "parent = $project AND name = $name", vars).await?
        else {
            return Ok(None);
        };
        let board_rid = row_rid(&row)?;
        let mut body = row_body(&row)?;
        body.insert("parent".into(), json!({ "project": project_name }));
        let frame_rows = read_owned(db, "frame", "project", &project).await?;
        let frame_names = name_map(&frame_rows)?;
        let mut vars = Object::new();
        vars.insert("board", board_rid);
        let edges: Vec<Json> = take0(
            db.query("SELECT name, position, viewport, mode, state, out FROM places WHERE in = $board ORDER BY name")
                .bind(vars),
        )
        .await?;
        let mut placements = Vec::new();
        for edge in &edges {
            let out = link_string(edge, "out")?;
            let frame_name = frame_names
                .get(&out)
                .ok_or_else(|| err_data(format!("places edge references unknown frame `{out}`")))?;
            placements.push(
                mapping::placement_from_edge(
                    &row_body(edge)?,
                    mapping::frame_file_name(frame_name),
                )
                .map_err(err_mapping)?,
            );
        }
        Ok(Some(
            mapping::board_from_body(&body, placements).map_err(err_mapping)?,
        ))
    }

    /// Read a theme document by project + (name, mode).
    pub async fn get_theme(
        &self,
        project_name: &str,
        name: &str,
        mode: &str,
    ) -> Result<Option<Theme>, StorageError> {
        let db = self.db();
        let Some(project) = resolve_project_read(db, project_name).await? else {
            return Ok(None);
        };
        let mut vars = Object::new();
        vars.insert("project", project);
        vars.insert("name", name);
        vars.insert("mode", mode);
        let Some(row) = read_one(
            db,
            "theme",
            "project = $project AND name = $name AND mode = $mode",
            vars,
        )
        .await?
        else {
            return Ok(None);
        };
        Ok(Some(
            mapping::theme_from_body(&row_body(&row)?).map_err(err_mapping)?,
        ))
    }

    /// Read a component by name (application-wide unique), returning the
    /// registry map key and the component.
    pub async fn get_component(
        &self,
        name: &str,
    ) -> Result<Option<(String, Component)>, StorageError> {
        let db = self.db();
        let mut vars = Object::new();
        vars.insert("name", name);
        let Some(row) = read_one(db, "component", "name = $name", vars).await? else {
            return Ok(None);
        };
        Ok(Some(
            mapping::component_from_body(&row_body(&row)?).map_err(err_mapping)?,
        ))
    }

    /// Read a design system document by project + short id.
    pub async fn get_design_system(
        &self,
        project_name: &str,
        ds_id: &str,
    ) -> Result<Option<DesignSystem>, StorageError> {
        let db = self.db();
        let Some(project) = resolve_project_read(db, project_name).await? else {
            return Ok(None);
        };
        let mut vars = Object::new();
        vars.insert("project", project);
        vars.insert("name", ds_id);
        let Some(row) = read_one(
            db,
            "design_system",
            "parent = $project AND name = $name",
            vars,
        )
        .await?
        else {
            return Ok(None);
        };
        let mut body = row_body(&row)?;
        body.insert("parent".into(), json!({ "project": project_name }));
        Ok(Some(
            mapping::design_system_from_body(&body).map_err(err_mapping)?,
        ))
    }

    /// Read an asset registry metadata record by project + name.
    pub async fn get_asset(
        &self,
        project_name: &str,
        name: &str,
    ) -> Result<Option<AssetRecord>, StorageError> {
        let db = self.db();
        let Some(project) = resolve_project_read(db, project_name).await? else {
            return Ok(None);
        };
        let mut vars = Object::new();
        vars.insert("project", project);
        vars.insert("name", name);
        let Some(row) = read_one(db, "asset", "project = $project AND name = $name", vars).await?
        else {
            return Ok(None);
        };
        let text = |field: &str| {
            row.get(field)
                .and_then(Json::as_str)
                .map(str::to_owned)
                .ok_or_else(|| err_data(format!("asset row has no `{field}`")))
        };
        Ok(Some(AssetRecord {
            name: text("name")?,
            kind: text("kind")?,
            hash: text("hash")?,
            mime: row.get("mime").and_then(Json::as_str).map(str::to_owned),
            width: row.get("width").and_then(Json::as_i64),
            height: row.get("height").and_then(Json::as_i64),
            origin_path: row
                .get("origin_path")
                .and_then(Json::as_str)
                .map(str::to_owned),
        }))
    }

    // -----------------------------------------------------------------------
    // Workspace read and live-update lookups (Phase 3b-1)
    // -----------------------------------------------------------------------

    /// Reconstruct the in-memory [`Workspace`] of a project from its
    /// records — the inverse of [`Store::ingest_workspace`], WITHOUT writing
    /// files. This is the storage-side read API the canvas builds its state
    /// from (Phase 3b-1; the canvas wiring itself is Phase 3b-2).
    ///
    /// The reconstruction applies the export mapping (docs/ir-project.md
    /// section 8) with the same documented normalizations as
    /// [`Store::export_project`]: workspace keys are the flatten convention
    /// file names (`<name>.board.json`, `<name>.frame.json`, ...), boards
    /// are in `project.boards` array order (menu order), placements are
    /// ordered by edge name, the frames/themes lists are name-sorted, and
    /// `components_dir` is reconstructed as `components` with one registry
    /// at `components/registry.json` when component records exist (set on
    /// the project after mapping, the same pattern export uses). Record
    /// links are dereferenced back to short names/paths exactly like export
    /// does, through the pre-loaded row maps. Fails with
    /// [`StorageError::Data`] when the project does not exist or a stored
    /// link dangles.
    pub async fn load_workspace(&self, project_name: &str) -> Result<Workspace, StorageError> {
        load_workspace(self.db(), project_name).await
    }

    /// List every project in the store, ordered by name — the canvas project
    /// picker (Phase 3b-1).
    pub async fn list_projects(&self) -> Result<Vec<ProjectEntry>, StorageError> {
        let rows: Vec<Json> = take0(
            self.db()
                .query("SELECT id, name, title FROM project ORDER BY name"),
        )
        .await?;
        rows.iter()
            .map(|row| {
                let text = |field: &str| {
                    row.get(field)
                        .and_then(Json::as_str)
                        .map(str::to_owned)
                        .ok_or_else(|| err_data(format!("project row has no `{field}`")))
                };
                Ok(ProjectEntry {
                    id: row_rid(row)?,
                    name: text("name")?,
                    title: text("title")?,
                })
            })
            .collect()
    }

    /// List the `places` edges pointing AT `frame` (the `<-places` reverse
    /// traversal), emitted deterministically by edge name — the reverse of
    /// [`Store::list_places`]. Each entry carries the board endpoint record
    /// id plus the edge data: the affected set a frame change repaints
    /// (Phase 3b-1).
    pub async fn list_placements_for_frame(
        &self,
        frame: &RecordId,
    ) -> Result<Vec<PlacementEdge>, StorageError> {
        let mut vars = Object::new();
        vars.insert("frame", frame.clone());
        let rows: Vec<Json> = take0(
            self.db()
                .query("SELECT id, name, position, viewport, mode, state, in FROM places WHERE out = $frame ORDER BY name")
                .bind(vars),
        )
        .await?;
        rows.iter()
            .map(|row| {
                let board = parse_rid(&link_string(row, "in")?)?;
                let mut edge = row_body(row)?;
                edge.remove("in");
                Ok(PlacementEdge {
                    board,
                    edge: Json::Object(edge),
                })
            })
            .collect()
    }

    /// Read a frame by its record id (the form live-query events carry),
    /// reconstructing the IR document (the theme link dereferenced to its
    /// `{name, mode}`).
    pub async fn get_frame_by_record_id(
        &self,
        frame: &RecordId,
    ) -> Result<Option<Frame>, StorageError> {
        let db = self.db();
        let mut vars = Object::new();
        vars.insert("id", frame.clone());
        let Some(row) = read_one(db, "frame", "id = $id", vars).await? else {
            return Ok(None);
        };
        let mut body = row_body(&row)?;
        let theme_link = link_string(&row, "theme")?;
        body.insert("theme".into(), deref_theme_read(db, &theme_link).await?);
        Ok(Some(mapping::frame_from_body(&body).map_err(err_mapping)?))
    }

    /// Read a board by its record id (the form live-query events carry),
    /// reconstructing the IR document with its placements rebuilt from the
    /// places edges (by edge name); the `parent` link is dereferenced back
    /// to the project name.
    pub async fn get_board_by_record_id(
        &self,
        board: &RecordId,
    ) -> Result<Option<Board>, StorageError> {
        let db = self.db();
        let mut vars = Object::new();
        vars.insert("id", board.clone());
        let Some(row) = read_one(db, "board", "id = $id", vars).await? else {
            return Ok(None);
        };
        let parent_link = link_string(&row, "parent")?;
        let project_rid = parse_rid(&parent_link)?;
        let project_name = project_name_read(db, &project_rid)
            .await?
            .ok_or_else(|| err_data(format!("board parent link `{parent_link}` dangles")))?;
        let board_rid = row_rid(&row)?;
        let mut body = row_body(&row)?;
        body.insert("parent".into(), json!({ "project": project_name }));
        let frame_rows = read_owned(db, "frame", "project", &project_rid).await?;
        let frame_names = name_map(&frame_rows)?;
        let mut vars = Object::new();
        vars.insert("board", board_rid);
        let edges: Vec<Json> = take0(
            db.query("SELECT name, position, viewport, mode, state, out FROM places WHERE in = $board ORDER BY name")
                .bind(vars),
        )
        .await?;
        let mut placements = Vec::new();
        for edge in &edges {
            let out = link_string(edge, "out")?;
            let frame_name = frame_names
                .get(&out)
                .ok_or_else(|| err_data(format!("places edge references unknown frame `{out}`")))?;
            placements.push(
                mapping::placement_from_edge(
                    &row_body(edge)?,
                    mapping::frame_file_name(frame_name),
                )
                .map_err(err_mapping)?,
            );
        }
        Ok(Some(
            mapping::board_from_body(&body, placements).map_err(err_mapping)?,
        ))
    }

    // -----------------------------------------------------------------------
    // Live-update lookups (Phase 3b-2)
    // -----------------------------------------------------------------------

    /// Read one `places` edge by its record id (the form live-query events
    /// carry) — the affected placement of a places event. Both endpoints
    /// are broken out; the edge data keeps every other field.
    pub async fn get_place_edge_by_record_id(
        &self,
        edge: &RecordId,
    ) -> Result<Option<PlacementEdgeRecord>, StorageError> {
        let mut vars = Object::new();
        vars.insert("id", edge.clone());
        let rows: Vec<Json> = take0(
            self.db()
                .query("SELECT id, name, position, viewport, mode, state, in, out FROM places WHERE id = $id")
                .bind(vars),
        )
        .await?;
        let Some(row) = rows.first() else {
            return Ok(None);
        };
        Ok(Some(placement_edge_record(row)?))
    }

    /// Read a theme by its record id (the form live-query events carry).
    pub async fn get_theme_by_record_id(
        &self,
        theme: &RecordId,
    ) -> Result<Option<Theme>, StorageError> {
        let db = self.db();
        let mut vars = Object::new();
        vars.insert("id", theme.clone());
        let Some(row) = read_one(db, "theme", "id = $id", vars).await? else {
            return Ok(None);
        };
        Ok(Some(
            mapping::theme_from_body(&row_body(&row)?).map_err(err_mapping)?,
        ))
    }

    /// Read a project by its record id (the form live-query events carry),
    /// reconstructing the IR document exactly like [`Store::get_project`].
    pub async fn get_project_by_record_id(
        &self,
        project: &RecordId,
    ) -> Result<Option<Project>, StorageError> {
        let db = self.db();
        let mut vars = Object::new();
        vars.insert("id", project.clone());
        let Some(row) = read_one(db, "project", "id = $id", vars).await? else {
            return Ok(None);
        };
        Ok(Some(project_from_row(db, &row).await?))
    }

    /// The record-id index rows of a project — the mapping the canvas
    /// builds its [`crate::live_update::RecordIndex`] from when the project
    /// opens from the store. Fails with [`StorageError::Data`] when the
    /// project does not exist.
    pub async fn record_index(&self, project_name: &str) -> Result<ProjectRecords, StorageError> {
        let db = self.db();
        let Some(project) = resolve_project_read(db, project_name).await? else {
            return Err(err_data(format!("project `{project_name}` not found")));
        };
        let board_rows = read_owned(db, "board", "parent", &project).await?;
        let frame_rows = read_owned(db, "frame", "project", &project).await?;
        let theme_rows = read_owned(db, "theme", "project", &project).await?;
        let component_rows = read_owned(db, "component", "project", &project).await?;

        let name_of = |row: &Json| -> Result<String, StorageError> {
            row.get("name")
                .and_then(Json::as_str)
                .map(str::to_owned)
                .ok_or_else(|| err_data("row has no `name` field"))
        };
        let mut boards = Vec::new();
        let mut placements = Vec::new();
        for row in &board_rows {
            let board_rid = row_rid(row)?;
            boards.push((board_rid.clone(), name_of(row)?));
            // The board's edges through the existing per-board read; the
            // `in` endpoint is the board itself, so it is broken out here.
            for edge_row in self.list_places(&board_rid).await? {
                let frame = parse_rid(&link_string(&edge_row, "out")?)?;
                let mut edge = row_body(&edge_row)?;
                edge.remove("out");
                placements.push(PlacementEdgeRecord {
                    id: row_rid(&edge_row)?,
                    board: board_rid.clone(),
                    frame,
                    edge: Json::Object(edge),
                });
            }
        }
        let frames = frame_rows
            .iter()
            .map(|row| Ok((row_rid(row)?, name_of(row)?)))
            .collect::<Result<Vec<_>, StorageError>>()?;
        let themes = theme_rows
            .iter()
            .map(|row| {
                let mode = row
                    .get("mode")
                    .and_then(Json::as_str)
                    .map(str::to_owned)
                    .ok_or_else(|| err_data("theme row has no `mode` field"))?;
                Ok((row_rid(row)?, name_of(row)?, mode))
            })
            .collect::<Result<Vec<_>, StorageError>>()?;
        let components = component_rows
            .iter()
            .map(|row| Ok((row_rid(row)?, name_of(row)?)))
            .collect::<Result<Vec<_>, StorageError>>()?;
        Ok(ProjectRecords {
            project,
            project_name: project_name.to_string(),
            boards,
            frames,
            themes,
            placements,
            components,
        })
    }

    /// The owning project record id and the `name` field of one record —
    /// the routing key for Create live events (their record id is unknown
    /// to the open project's index) and the reread key for components
    /// (Phase 3b-2). Returns `None` when the record does not exist.
    ///
    /// Ownership resolves through the schema's ownership links: `project`
    /// on frames/themes/components/assets, `parent` on boards/design
    /// systems, and `in` → board → `parent` on places edges; a project
    /// record is its own owner.
    pub async fn record_owner(
        &self,
        table: &str,
        rid: &RecordId,
    ) -> Result<Option<(RecordId, String)>, StorageError> {
        let db = self.db();
        let mut vars = Object::new();
        vars.insert("id", rid.clone());
        if table == "project" {
            let rows: Vec<Json> = take0(
                db.query("SELECT name FROM project WHERE id = $id")
                    .bind(vars),
            )
            .await?;
            let Some(row) = rows.first() else {
                return Ok(None);
            };
            let name = row
                .get("name")
                .and_then(Json::as_str)
                .ok_or_else(|| err_data("project row has no `name` field"))?;
            return Ok(Some((rid.clone(), name.to_string())));
        }
        if table == "places" {
            let rows: Vec<Json> = take0(
                db.query("SELECT name, in FROM places WHERE id = $id")
                    .bind(vars),
            )
            .await?;
            let Some(row) = rows.first() else {
                return Ok(None);
            };
            let name = row
                .get("name")
                .and_then(Json::as_str)
                .ok_or_else(|| err_data("places row has no `name` field"))?;
            let board = parse_rid(&link_string(row, "in")?)?;
            let mut vars = Object::new();
            vars.insert("id", board);
            let rows: Vec<Json> = take0(
                db.query("SELECT parent FROM board WHERE id = $id")
                    .bind(vars),
            )
            .await?;
            let Some(board_row) = rows.first() else {
                return Ok(None);
            };
            let owner = parse_rid(&link_string(board_row, "parent")?)?;
            return Ok(Some((owner, name.to_string())));
        }
        let ownership_field = match table {
            "board" | "design_system" => "parent",
            "frame" | "theme" | "component" | "asset" => "project",
            _ => {
                return Err(err_data(format!(
                    "cannot resolve the owning project of table `{table}`"
                )));
            }
        };
        let rows: Vec<Json> = take0(
            db.query(format!(
                "SELECT name, {ownership_field} FROM {table} WHERE id = $id"
            ))
            .bind(vars),
        )
        .await?;
        let Some(row) = rows.first() else {
            return Ok(None);
        };
        let name = row
            .get("name")
            .and_then(Json::as_str)
            .ok_or_else(|| err_data(format!("{table} row has no `name` field")))?;
        let owner = parse_rid(&link_string(row, ownership_field)?)?;
        Ok(Some((owner, name.to_string())))
    }

    // -----------------------------------------------------------------------
    // Delete
    // -----------------------------------------------------------------------

    /// Delete a project by name. Ownership links are `ON DELETE CASCADE`, so
    /// its boards, frames, themes, components, design system and assets are
    /// removed with it (a project cascade is not blocked by the `frame.theme`
    /// REJECT — the frames go too).
    pub async fn delete_project(&self, name: &str) -> Result<(), StorageError> {
        let tx = self.db().clone().begin().await.map_err(err_query)?;
        let result = async {
            let mut vars = Object::new();
            vars.insert("name", name);
            delete_where(&tx, "project", "name = $name", vars).await
        }
        .await;
        commit_or_cancel(tx, result).await
    }

    /// Delete a board by project + short id. Its places edges are removed by
    /// the engine's relation-edge lifecycle.
    pub async fn delete_board(
        &self,
        project_name: &str,
        board_id: &str,
    ) -> Result<(), StorageError> {
        let tx = self.db().clone().begin().await.map_err(err_query)?;
        let result = async {
            let project = resolve_project(&tx, project_name).await?;
            let mut vars = Object::new();
            vars.insert("project", project);
            vars.insert("name", board_id);
            delete_where(&tx, "board", "parent = $project AND name = $name", vars).await
        }
        .await;
        commit_or_cancel(tx, result).await
    }

    /// Delete a frame by project + short id.
    pub async fn delete_frame(
        &self,
        project_name: &str,
        frame_id: &str,
    ) -> Result<(), StorageError> {
        let tx = self.db().clone().begin().await.map_err(err_query)?;
        let result = async {
            let project = resolve_project(&tx, project_name).await?;
            let mut vars = Object::new();
            vars.insert("project", project);
            vars.insert("name", frame_id);
            delete_where(&tx, "frame", "project = $project AND name = $name", vars).await
        }
        .await;
        commit_or_cancel(tx, result).await
    }

    /// Delete a theme document by project + (name, mode). A theme referenced
    /// by a frame's `theme` link is protected by `ON DELETE REJECT` — the
    /// delete fails until the referencing frames are removed.
    pub async fn delete_theme(
        &self,
        project_name: &str,
        name: &str,
        mode: &str,
    ) -> Result<(), StorageError> {
        let tx = self.db().clone().begin().await.map_err(err_query)?;
        let result = async {
            let project = resolve_project(&tx, project_name).await?;
            let mut vars = Object::new();
            vars.insert("project", project);
            vars.insert("name", name);
            vars.insert("mode", mode);
            delete_where(
                &tx,
                "theme",
                "project = $project AND name = $name AND mode = $mode",
                vars,
            )
            .await
        }
        .await;
        commit_or_cancel(tx, result).await
    }

    /// Delete a component by name (application-wide unique).
    pub async fn delete_component(&self, name: &str) -> Result<(), StorageError> {
        let tx = self.db().clone().begin().await.map_err(err_query)?;
        let result = async {
            let mut vars = Object::new();
            vars.insert("name", name);
            delete_where(&tx, "component", "name = $name", vars).await
        }
        .await;
        commit_or_cancel(tx, result).await
    }

    /// Delete a design system document by project + short id.
    pub async fn delete_design_system(
        &self,
        project_name: &str,
        ds_id: &str,
    ) -> Result<(), StorageError> {
        let tx = self.db().clone().begin().await.map_err(err_query)?;
        let result = async {
            let project = resolve_project(&tx, project_name).await?;
            let mut vars = Object::new();
            vars.insert("project", project);
            vars.insert("name", ds_id);
            delete_where(
                &tx,
                "design_system",
                "parent = $project AND name = $name",
                vars,
            )
            .await
        }
        .await;
        commit_or_cancel(tx, result).await
    }

    /// Delete an asset registry metadata record by project + name.
    pub async fn delete_asset(&self, project_name: &str, name: &str) -> Result<(), StorageError> {
        let tx = self.db().clone().begin().await.map_err(err_query)?;
        let result = async {
            let project = resolve_project(&tx, project_name).await?;
            let mut vars = Object::new();
            vars.insert("project", project);
            vars.insert("name", name);
            delete_where(&tx, "asset", "project = $project AND name = $name", vars).await
        }
        .await;
        commit_or_cancel(tx, result).await
    }
}

/// The ingest orchestration, inside the caller's transaction.
async fn ingest_workspace_tx(tx: &Transaction<Any>, ws: &Workspace) -> Result<(), StorageError> {
    let project = ws
        .project
        .as_ref()
        .ok_or_else(|| err_data("workspace has no project document"))?;

    // 1. Project record first (boards are linked onto it in step 4). The
    //    revision is appended in step 4, once `boards` is set, so the
    //    snapshot captures the full content.
    let project_body = mapping::project_to_body(project);
    let project_content = build_project_content(&project_body, &[]);
    let mut key_vars = Object::new();
    key_vars.insert("name", project.meta.id.as_str());
    // project keeps IR-string created/updated: no storage timestamps.
    let project_rid = write_doc(
        tx,
        "project",
        "name = $name",
        key_vars,
        &project_content,
        false,
    )
    .await?;

    // 2. Themes (project ownership link). Frames reference them in step 5.
    for theme in &ws.themes {
        save_theme_tx(tx, &project_rid, theme).await?;
    }

    // 3. Boards (parent -> project). ws.boards is in project.boards order
    //    (the loader pushes in list order), which is the menu order.
    let mut board_rids_in_order: Vec<RecordId> = Vec::new();
    let mut board_rid_by_name: BTreeMap<String, RecordId> = BTreeMap::new();
    for (_path, board) in &ws.boards {
        let rid = save_board_tx(tx, &project_rid, board).await?;
        board_rid_by_name.insert(board.meta.id.clone(), rid.clone());
        board_rids_in_order.push(rid);
    }

    // 4. Set project.boards to the ordered board links (dual encoding with
    //    board.parent, one transaction), then append the project revision
    //    capturing the full content.
    let full_project_content = build_project_content(&project_body, &board_rids_in_order);
    {
        let mut vars = Object::new();
        vars.insert("id", project_rid.clone());
        vars.insert("content", Sv::Object(full_project_content.clone()));
        take0::<Json>(tx.query("UPDATE $id CONTENT $content").bind(vars)).await?;
    }
    append_revision(
        tx,
        &project_rid,
        &full_project_content,
        Some(project.schema_version.0.as_str()),
    )
    .await?;

    // 5. Frames (project link + theme link resolved through the unique
    //    index). Track both the workspace path and the short id for
    //    placement resolution and export.
    let mut frame_rid_by_path: BTreeMap<String, RecordId> = BTreeMap::new();
    for (path, frame) in &ws.frames {
        let rid = save_frame_tx(tx, &project_rid, frame).await?;
        frame_rid_by_path.insert(path.clone(), rid);
    }

    // 6. Places edges (board -> frame), after both endpoints exist
    //    (places is ENFORCED). A placement's `frame` is a workspace path.
    for (_path, board) in &ws.boards {
        let board_rid = board_rid_by_name
            .get(&board.meta.id)
            .ok_or_else(|| err_data(format!("board `{}` was not written", board.meta.id)))?;
        for placement in &board.frames {
            let frame_rid = frame_rid_by_path.get(&placement.frame).ok_or_else(|| {
                err_data(format!(
                    "placement `{}` references unknown frame `{}`",
                    placement.id, placement.frame
                ))
            })?;
            relate_place_tx(tx, board_rid, frame_rid, placement).await?;
        }
    }

    // 7. Components (one record per registry map entry).
    for (_path, registry) in &ws.registries {
        for (name, component) in &registry.components {
            save_component_tx(
                tx,
                &project_rid,
                name,
                component,
                registry.schema_version.as_ref(),
            )
            .await?;
        }
    }

    // 8. Design system.
    if let Some(ds) = &ws.design_system {
        save_design_system_tx(tx, &project_rid, ds).await?;
    }

    // 9. Assets: load_project does not load an asset registry yet (planned),
    //    so there is nothing to ingest here.

    Ok(())
}

// ---------------------------------------------------------------------------
// Export orchestration (read-only)
// ---------------------------------------------------------------------------

/// The fixed conventional directory of the exported component registry.
/// The loader discovers registries only by scanning `components_dir` — a
/// DIRECTORY of `*.json` registry files (`scan_json_files` reads it with
/// `read_dir`, so a plain file path would not load) — so the decided
/// one-registry-per-project export (docs/ir-project.md section 6 "Export
/// convention (decided)") writes a fixed directory holding one fixed file,
/// and the exported `project.json` points its `components_dir` here.
/// `project.components_dir` itself is not stored (a documented
/// normalization), so export reconstructs it from the presence of component
/// records.
// `pub(crate)` since Phase 3b-2: the live-update layer (`crate::live_update`)
// reconstructs the same conventional layout when a component event creates
// the project's first registry.
pub(crate) const EXPORTED_COMPONENTS_DIR: &str = "components";

/// The fixed conventional registry file inside [`EXPORTED_COMPONENTS_DIR`]
/// (`components/registry.json` — the same path the loader's own test
/// fixture uses). A registry has no short id of its own, so there is no
/// `<name>` for the flatten `<name>.<kind>.json` convention; the fixed
/// name mirrors how `design_system.json` loads by fixed name.
pub(crate) const EXPORTED_REGISTRY_FILE: &str = "components/registry.json";

/// Read every row of `table` owned by `project` through the given ownership
/// field (`project` or `parent`).
async fn read_owned(
    db: &surrealdb::Surreal<Any>,
    table: &str,
    ownership_field: &str,
    project: &RecordId,
) -> Result<Vec<Json>, StorageError> {
    let mut vars = Object::new();
    vars.insert("project", project.clone());
    take0(
        db.query(format!(
            "SELECT * FROM {table} WHERE {ownership_field} = $project"
        ))
        .bind(vars),
    )
    .await
}

/// Dereference a theme record link to its `{"name", "mode"}` short reference
/// using the pre-loaded theme rows (keyed by record id SQL string).
fn deref_theme(themes: &BTreeMap<String, Json>, link: &str) -> Result<Json, StorageError> {
    let row = themes
        .get(link)
        .ok_or_else(|| err_data(format!("frame references unknown theme `{link}`")))?;
    Ok(json!({ "name": row.get("name"), "mode": row.get("mode") }))
}

async fn export_project(
    db: &surrealdb::Surreal<Any>,
    project_name: &str,
    target: &Path,
) -> Result<Workspace, StorageError> {
    // 1. The project record.
    let mut vars = Object::new();
    vars.insert("name", project_name);
    let rows: Vec<Json> = take0(
        db.query("SELECT * FROM project WHERE name = $name")
            .bind(vars),
    )
    .await?;
    let project_row = rows
        .first()
        .ok_or_else(|| err_data(format!("project `{project_name}` not found")))?;
    let project_rid = row_rid(project_row)?;

    // 2. Load every owned record up front; links are resolved through these
    //    maps (no per-link queries).
    let board_rows = read_owned(db, "board", "parent", &project_rid).await?;
    let frame_rows = read_owned(db, "frame", "project", &project_rid).await?;
    let theme_rows = read_owned(db, "theme", "project", &project_rid).await?;
    let ds_rows = read_owned(db, "design_system", "parent", &project_rid).await?;
    let component_rows = read_owned(db, "component", "project", &project_rid).await?;

    let theme_by_rid: BTreeMap<String, Json> = theme_rows
        .iter()
        .map(|row| Ok((row_id_string(row)?, row.clone())))
        .collect::<Result<_, StorageError>>()?;
    let frame_by_rid: BTreeMap<String, Json> = frame_rows
        .iter()
        .map(|row| Ok((row_id_string(row)?, row.clone())))
        .collect::<Result<_, StorageError>>()?;
    let board_by_rid: BTreeMap<String, Json> = board_rows
        .iter()
        .map(|row| Ok((row_id_string(row)?, row.clone())))
        .collect::<Result<_, StorageError>>()?;

    std::fs::create_dir_all(target)
        .map_err(|e| err_data(format!("cannot create {}: {e}", target.display())))?;

    // 3. Themes -> `<name>.theme.json` / `<name>.<mode>.theme.json`.
    let mut theme_file_names: Vec<String> = Vec::new();
    let mut themes: Vec<Theme> = Vec::new();
    for row in &theme_rows {
        let body = row_body(row)?;
        let theme = mapping::theme_from_body(&body).map_err(err_mapping)?;
        let file_name =
            mapping::theme_file_name(&theme.name, &theme.mode, theme.extends.as_deref());
        write_document(target, &file_name, &Document::Theme(theme.clone()))?;
        theme_file_names.push(file_name);
        themes.push(theme);
    }
    theme_file_names.sort();

    // 4. Frames -> `<name>.frame.json`, theme link dereferenced to {name, mode}.
    let mut frame_file_names: Vec<String> = Vec::new();
    let mut frames: Vec<(String, Frame)> = Vec::new();
    for row in &frame_rows {
        let mut body = row_body(row)?;
        let theme_link = link_string(row, "theme")?;
        body.insert("theme".into(), deref_theme(&theme_by_rid, &theme_link)?);
        let frame = mapping::frame_from_body(&body).map_err(err_mapping)?;
        let file_name = mapping::frame_file_name(&frame.id);
        write_document(
            target,
            &file_name,
            &Document::Frame(Box::new(frame.clone())),
        )?;
        frame_file_names.push(file_name);
        frames.push((frame.id.clone(), frame));
    }
    frame_file_names.sort();
    frames.sort_by(|a, b| a.0.cmp(&b.0));

    // 5. Boards -> `<name>.board.json`, in project.boards array order, with
    //    placements rebuilt from the places edges (emitted by edge name).
    let boards_array: Vec<String> = project_row
        .get("boards")
        .and_then(Json::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Json::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let mut board_file_names: Vec<String> = Vec::new();
    let mut boards: Vec<(String, Board)> = Vec::new();
    for board_link in &boards_array {
        let row = board_by_rid.get(board_link).ok_or_else(|| {
            err_data(format!(
                "project.boards references unknown board `{board_link}`"
            ))
        })?;
        let board_rid = row_rid(row)?;
        let mut body = row_body(row)?;
        body.insert("parent".into(), json!({ "project": project_name }));
        // Placements from the ->places->frame edges, emitted by edge name.
        let edges = {
            let mut vars = Object::new();
            vars.insert("board", board_rid.clone());
            take0(
                db.query("SELECT name, position, viewport, mode, state, out FROM places WHERE in = $board ORDER BY name")
                    .bind(vars),
            )
            .await?
        };
        let mut placements: Vec<Placement> = Vec::new();
        for edge in &edges {
            let frame_link = link_string(edge, "out")?;
            let frame_row = frame_by_rid.get(&frame_link).ok_or_else(|| {
                err_data(format!(
                    "places edge references unknown frame `{frame_link}`"
                ))
            })?;
            let frame_name = frame_row
                .get("name")
                .and_then(Json::as_str)
                .ok_or_else(|| err_data("frame row has no `name`"))?;
            let edge_body = row_body(edge)?;
            placements.push(
                mapping::placement_from_edge(&edge_body, mapping::frame_file_name(frame_name))
                    .map_err(err_mapping)?,
            );
        }
        let board = mapping::board_from_body(&body, placements).map_err(err_mapping)?;
        let file_name = mapping::board_file_name(&board.meta.id);
        write_document(target, &file_name, &Document::Board(board.clone()))?;
        board_file_names.push(file_name);
        boards.push((board.meta.id.clone(), board));
    }

    // 6. Design system -> `design_system.json` (loaded by fixed name).
    if let Some(row) = ds_rows.first() {
        let mut body = row_body(row)?;
        body.insert("parent".into(), json!({ "project": project_name }));
        let ds = mapping::design_system_from_body(&body).map_err(err_mapping)?;
        write_document(target, "design_system.json", &Document::DesignSystem(ds))?;
    }

    // 7. Components -> ONE `ComponentRegistry` document per project (the
    //    decided export convention, docs/ir-project.md section 6/8): a
    //    single registry map of all the project's component records, keyed
    //    by `name`, under the `{"ComponentRegistry": ...}` root tag. The
    //    original multi-file grouping is not preserved (it is not stored).
    //    The document goes to the fixed conventional
    //    `components/registry.json` (see EXPORTED_COMPONENTS_DIR): the
    //    loader discovers registries only through a `components_dir`
    //    directory scan, so a fixed directory with one fixed file is the
    //    minimal layout that reloads, and step 8 points the exported
    //    `project.json`'s `components_dir` at it. No component records ->
    //    no registry file and no `components_dir` (absent = no project
    //    registry, docs/ir-project.md section 3).
    let mut components: BTreeMap<String, Component> = BTreeMap::new();
    let mut schema_versions: BTreeSet<Option<String>> = BTreeSet::new();
    for row in &component_rows {
        let body = row_body(row)?;
        schema_versions.insert(
            body.get("schema_version")
                .and_then(Json::as_str)
                .map(str::to_owned),
        );
        let (name, component) = mapping::component_from_body(&body).map_err(err_mapping)?;
        components.insert(name, component);
    }
    if !components.is_empty() {
        // The registry's own `schema_version` is reconstructed when every
        // record agrees on one value (the common single-registry-file
        // case); mixed or absent versions export as absent — the IR dialect
        // version is centralized at the project root, and the per-file
        // grouping that carried the versions is not preserved.
        let schema_version = if schema_versions.len() == 1 {
            schema_versions
                .into_iter()
                .next()
                .flatten()
                .map(SchemaVersion)
        } else {
            None
        };
        let registry = ComponentRegistry {
            schema_version,
            components,
        };
        let components_dir = target.join(EXPORTED_COMPONENTS_DIR);
        std::fs::create_dir_all(&components_dir)
            .map_err(|e| err_data(format!("cannot create {}: {e}", components_dir.display())))?;
        write_document(
            target,
            EXPORTED_REGISTRY_FILE,
            &Document::ComponentRegistry(registry),
        )?;
    }

    // 8. Project -> `project.json`, meta re-nested, boards in array order,
    //    frames/themes lists reconstructed name-sorted (flatten convention).
    //    `components_dir` points at the fixed conventional registry location
    //    when step 7 wrote one: it is not stored (a documented
    //    normalization), and without it the loader would never scan the
    //    registry — the exported project would load but lose its components.
    let project_body = row_body(project_row)?;
    let mut project = mapping::project_from_body(
        &project_body,
        board_file_names,
        if frame_file_names.is_empty() {
            None
        } else {
            Some(frame_file_names)
        },
        if theme_file_names.is_empty() {
            None
        } else {
            Some(theme_file_names)
        },
    )
    .map_err(err_mapping)?;
    if !component_rows.is_empty() {
        project.components_dir = Some(EXPORTED_COMPONENTS_DIR.to_string());
    }
    write_document(target, "project.json", &Document::Project(project))?;

    // 9. Verify by loading the exported directory with the unchanged loader.
    let workspace = crate::loader::load_project(target)
        .map_err(|e| err_data(format!("exported workspace failed to load: {e}")))?;
    Ok(workspace)
}

/// Write one document file (root tag restored by the `Document` serialization).
fn write_document(target: &Path, file_name: &str, document: &Document) -> Result<(), StorageError> {
    let path = target.join(file_name);
    std::fs::write(&path, document.to_json_pretty())
        .map_err(|e| err_data(format!("cannot write {}: {e}", path.display())))
}

// ---------------------------------------------------------------------------
// Workspace reconstruction (read-only, Phase 3b-1)
// ---------------------------------------------------------------------------

/// Reconstruct the in-memory [`Workspace`] of `project_name` from its
/// records — the inverse of [`Store::ingest_workspace`], without writing
/// files. The reads mirror [`export_project`] step for step (same helpers,
/// same link dereferencing, same normalizations); only the file writes are
/// replaced by [`Workspace`] assembly. See [`Store::load_workspace`].
async fn load_workspace(
    db: &surrealdb::Surreal<Any>,
    project_name: &str,
) -> Result<Workspace, StorageError> {
    // 1. The project record.
    let mut vars = Object::new();
    vars.insert("name", project_name);
    let rows: Vec<Json> = take0(
        db.query("SELECT * FROM project WHERE name = $name")
            .bind(vars),
    )
    .await?;
    let project_row = rows
        .first()
        .ok_or_else(|| err_data(format!("project `{project_name}` not found")))?;
    let project_rid = row_rid(project_row)?;

    // 2. Load every owned record up front; links are resolved through these
    //    maps (no per-link queries), exactly like export.
    let board_rows = read_owned(db, "board", "parent", &project_rid).await?;
    let frame_rows = read_owned(db, "frame", "project", &project_rid).await?;
    let theme_rows = read_owned(db, "theme", "project", &project_rid).await?;
    let ds_rows = read_owned(db, "design_system", "parent", &project_rid).await?;
    let component_rows = read_owned(db, "component", "project", &project_rid).await?;

    let theme_by_rid: BTreeMap<String, Json> = theme_rows
        .iter()
        .map(|row| Ok((row_id_string(row)?, row.clone())))
        .collect::<Result<_, StorageError>>()?;
    let frame_by_rid: BTreeMap<String, Json> = frame_rows
        .iter()
        .map(|row| Ok((row_id_string(row)?, row.clone())))
        .collect::<Result<_, StorageError>>()?;
    let board_by_rid: BTreeMap<String, Json> = board_rows
        .iter()
        .map(|row| Ok((row_id_string(row)?, row.clone())))
        .collect::<Result<_, StorageError>>()?;

    let mut ws = Workspace::default();

    // 3. Themes -> ws.themes, name-sorted by their flatten file name (the
    //    documented normalization; the loader's discovery order is sorted
    //    too).
    let mut themes: Vec<(String, Theme)> = Vec::new();
    for row in &theme_rows {
        let theme = mapping::theme_from_body(&row_body(row)?).map_err(err_mapping)?;
        let file_name =
            mapping::theme_file_name(&theme.name, &theme.mode, theme.extends.as_deref());
        themes.push((file_name, theme));
    }
    themes.sort_by(|a, b| a.0.cmp(&b.0));
    let theme_file_names: Vec<String> = themes.iter().map(|(name, _)| name.clone()).collect();
    ws.themes = themes.into_iter().map(|(_, theme)| theme).collect();

    // 4. Frames -> ws.frames keyed by the flatten file name, the theme link
    //    dereferenced to {name, mode}, name-sorted.
    let mut frames: Vec<(String, Frame)> = Vec::new();
    for row in &frame_rows {
        let mut body = row_body(row)?;
        let theme_link = link_string(row, "theme")?;
        body.insert("theme".into(), deref_theme(&theme_by_rid, &theme_link)?);
        let frame = mapping::frame_from_body(&body).map_err(err_mapping)?;
        let file_name = mapping::frame_file_name(&frame.id);
        frames.push((file_name, frame));
    }
    frames.sort_by(|a, b| a.0.cmp(&b.0));
    let frame_file_names: Vec<String> = frames.iter().map(|(name, _)| name.clone()).collect();

    // 5. Boards -> ws.boards keyed by the flatten file name, in
    //    project.boards array order (menu order), placements rebuilt from
    //    the places edges (emitted by edge name).
    let boards_array: Vec<String> = project_row
        .get("boards")
        .and_then(Json::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Json::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let mut board_file_names: Vec<String> = Vec::new();
    let mut boards: Vec<(String, Board)> = Vec::new();
    for board_link in &boards_array {
        let row = board_by_rid.get(board_link).ok_or_else(|| {
            err_data(format!(
                "project.boards references unknown board `{board_link}`"
            ))
        })?;
        let board_rid = row_rid(row)?;
        let mut body = row_body(row)?;
        body.insert("parent".into(), json!({ "project": project_name }));
        let edges = {
            let mut vars = Object::new();
            vars.insert("board", board_rid);
            take0(
                db.query("SELECT name, position, viewport, mode, state, out FROM places WHERE in = $board ORDER BY name")
                    .bind(vars),
            )
            .await?
        };
        let mut placements: Vec<Placement> = Vec::new();
        for edge in &edges {
            let frame_link = link_string(edge, "out")?;
            let frame_row = frame_by_rid.get(&frame_link).ok_or_else(|| {
                err_data(format!(
                    "places edge references unknown frame `{frame_link}`"
                ))
            })?;
            let frame_name = frame_row
                .get("name")
                .and_then(Json::as_str)
                .ok_or_else(|| err_data("frame row has no `name`"))?;
            placements.push(
                mapping::placement_from_edge(
                    &row_body(edge)?,
                    mapping::frame_file_name(frame_name),
                )
                .map_err(err_mapping)?,
            );
        }
        let board = mapping::board_from_body(&body, placements).map_err(err_mapping)?;
        let file_name = mapping::board_file_name(&board.meta.id);
        board_file_names.push(file_name.clone());
        boards.push((file_name, board));
    }

    // 6. Design system (export writes it by fixed name; one record per
    //    project here).
    if let Some(row) = ds_rows.first() {
        let mut body = row_body(row)?;
        body.insert("parent".into(), json!({ "project": project_name }));
        ws.design_system = Some(mapping::design_system_from_body(&body).map_err(err_mapping)?);
    }

    // 7. Components -> ONE ComponentRegistry at the fixed conventional
    //    workspace key (the decided export convention, docs/ir-project.md
    //    section 6); the registry schema_version is reconstructed when
    //    every record agrees on one value, exactly like export. No component
    //    records -> no registry (absent = no project registry).
    let mut components: BTreeMap<String, Component> = BTreeMap::new();
    let mut schema_versions: BTreeSet<Option<String>> = BTreeSet::new();
    for row in &component_rows {
        let body = row_body(row)?;
        schema_versions.insert(
            body.get("schema_version")
                .and_then(Json::as_str)
                .map(str::to_owned),
        );
        let (name, component) = mapping::component_from_body(&body).map_err(err_mapping)?;
        components.insert(name, component);
    }
    if !components.is_empty() {
        let schema_version = if schema_versions.len() == 1 {
            schema_versions
                .into_iter()
                .next()
                .flatten()
                .map(SchemaVersion)
        } else {
            None
        };
        ws.registries.push((
            EXPORTED_REGISTRY_FILE.to_string(),
            ComponentRegistry {
                schema_version,
                components,
            },
        ));
    }

    // 8. The project: meta re-nested, boards in array order, frames/themes
    //    lists reconstructed name-sorted; `components_dir` is set after
    //    mapping when component records exist (not stored — the same
    //    pattern export uses).
    let project_body = row_body(project_row)?;
    let mut project = mapping::project_from_body(
        &project_body,
        board_file_names,
        if frame_file_names.is_empty() {
            None
        } else {
            Some(frame_file_names)
        },
        if theme_file_names.is_empty() {
            None
        } else {
            Some(theme_file_names)
        },
    )
    .map_err(err_mapping)?;
    if !component_rows.is_empty() {
        project.components_dir = Some(EXPORTED_COMPONENTS_DIR.to_string());
    }
    ws.project = Some(project);

    ws.boards = boards;
    ws.frames = frames;
    Ok(ws)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::loader::load_project;
    use crate::validate::{Severity, validate_workspace};
    use crate::values::Position;

    fn example_dir(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("examples")
            .join(name)
    }

    // -- Minimal fixtures for the CRUD/constraint tests ----------------------

    fn test_project(id: &str) -> Project {
        let doc = Document::from_json(&format!(
            r#"{{"Project":{{"schema_version":"1.0.0","meta":{{"id":"{id}","name":"Test","author":"a","created":"2026-12-21","updated":"2026-12-21"}},"defaults":{{"theme":"brand","mode":"light"}},"boards":[]}}}}"#
        ))
        .unwrap();
        let Document::Project(p) = doc else {
            panic!("expected Project")
        };
        p
    }

    fn test_theme(name: &str, mode: &str) -> Theme {
        let doc = Document::from_json(&format!(
            r#"{{"Theme":{{"name":"{name}","mode":"{mode}"}}}}"#
        ))
        .unwrap();
        let Document::Theme(t) = doc else {
            panic!("expected Theme")
        };
        t
    }

    fn test_frame(id: &str, theme_name: &str, theme_mode: &str) -> Frame {
        let doc = Document::from_json(&format!(
            r#"{{"Frame":{{"id":"{id}","theme":{{"name":"{theme_name}","mode":"{theme_mode}"}},"viewport":{{"preset":"desktop"}},"root":{{"id":"root","type":"page"}}}}}}"#
        ))
        .unwrap();
        let Document::Frame(f) = doc else {
            panic!("expected Frame")
        };
        *f
    }

    fn test_board(id: &str, project: &str) -> Board {
        let doc = Document::from_json(&format!(
            r#"{{"Board":{{"meta":{{"id":"{id}"}},"parent":{{"project":"{project}"}},"frames":[]}}}}"#
        ))
        .unwrap();
        let Document::Board(b) = doc else {
            panic!("expected Board")
        };
        b
    }

    fn test_placement(id: &str, frame_path: &str) -> Placement {
        Placement {
            id: id.into(),
            frame: frame_path.into(),
            position: Position { x: 0, y: 0 },
            viewport: None,
            mode: None,
            state: None,
        }
    }

    fn test_component() -> Component {
        serde_json::from_str(
            r#"{"title":"Button","props_schema":{"label":"string"},"root":{"id":"self","type":"button"}}"#,
        )
        .unwrap()
    }

    fn test_design_system(project: &str) -> DesignSystem {
        serde_json::from_str(&format!(
            r#"{{"meta":{{"id":"default"}},"parent":{{"project":"{project}"}},"theme":"brand","components":[]}}"#
        ))
        .unwrap()
    }

    /// Row count of a table (0 when empty — GROUP ALL yields no row).
    async fn count(store: &Store, table: &str) -> i64 {
        let rows: Vec<Json> = take0(
            store
                .db()
                .query(format!("SELECT count() FROM {table} GROUP ALL")),
        )
        .await
        .expect("count");
        rows.first()
            .and_then(|r| r.get("count"))
            .and_then(Json::as_i64)
            .unwrap_or(0)
    }

    /// The record id of a row by its `name` field (the form live-query
    /// events carry).
    async fn rid_of(store: &Store, table: &str, name: &str) -> RecordId {
        let mut vars = Object::new();
        vars.insert("name", name);
        let rows: Vec<Json> = take0(
            store
                .db()
                .query(format!("SELECT id FROM {table} WHERE name = $name"))
                .bind(vars),
        )
        .await
        .expect("select id");
        row_rid(rows.first().expect("a row")).expect("record id")
    }

    /// Index a workspace's documents by (kind, id) for content comparison.
    /// Themes are keyed by (name, mode); registries hold many components and
    /// are keyed by their path.
    fn index_workspace(ws: &Workspace) -> BTreeMap<String, Document> {
        let mut map = BTreeMap::new();
        if let Some(p) = &ws.project {
            map.insert(
                format!("Project:{}", p.meta.id),
                Document::Project(p.clone()),
            );
        }
        for (path, b) in &ws.boards {
            map.insert(format!("Board:{}", b.meta.id), Document::Board(b.clone()));
            let _ = path;
        }
        for (path, f) in &ws.frames {
            map.insert(
                format!("Frame:{}", f.id),
                Document::Frame(Box::new(f.clone())),
            );
            let _ = path;
        }
        for t in &ws.themes {
            map.insert(
                format!("Theme:{}:{}", t.name, t.mode),
                Document::Theme(t.clone()),
            );
        }
        if let Some(ds) = &ws.design_system {
            map.insert(
                format!("DesignSystem:{}", ds.meta.id),
                Document::DesignSystem(ds.clone()),
            );
        }
        map
    }

    #[test]
    fn project_slug_derives_short_ids_and_rejects_unusable_titles() {
        assert_eq!(project_slug("Hello Tabs").unwrap(), "hello-tabs");
        assert_eq!(
            project_slug("  My   New_Project -- v2  ").unwrap(),
            "my-new-project-v2"
        );
        assert_eq!(project_slug("123").unwrap(), "123");
        assert_eq!(project_slug("Café").unwrap(), "caf");
        assert_eq!(
            project_slug("---").unwrap_err().to_string(),
            "store data error: project title must contain at least one ASCII letter or digit"
        );
        assert!(project_slug("  ").is_err());
        assert!(project_slug("").is_err());
    }

    #[test]
    fn empty_project_workspace_has_the_locked_shape_and_validates() {
        let ws = empty_project_workspace("my-project", "My Project");
        let project = ws.project.as_ref().expect("project root");
        assert_eq!(project.schema_version.0, CURRENT_SCHEMA_VERSION);
        assert_eq!(project.meta.id, "my-project");
        assert_eq!(project.meta.name, "My Project");
        assert_eq!(project.meta.created, project.meta.updated);
        assert_eq!(project.meta.created.len(), 10);
        assert_eq!(project.boards, vec!["main.board.json"]);
        assert!(project.frames.is_none());
        assert!(project.themes.is_none());

        assert_eq!(ws.boards.len(), 1);
        let (path, board) = &ws.boards[0];
        assert_eq!(path, "main.board.json");
        assert_eq!(board.meta.id, "main");
        assert_eq!(board.meta.title.as_deref(), Some("Main"));
        assert_eq!(board.parent.project, "my-project");
        assert!(board.frames.is_empty());
        assert!(ws.frames.is_empty());
        assert!(ws.themes.is_empty());

        let findings = validate_workspace(&ws);
        assert!(
            findings.is_empty(),
            "a new empty project validates cleanly: {findings:?}"
        );
    }

    /// Proof of the required creation round-trip: the shared creation path
    /// -> store read -> flatten export -> `load_project` ->
    /// `validate_workspace`. Also pins duplicate and invalid-title errors.
    #[tokio::test(flavor = "multi_thread")]
    async fn create_project_round_trip_loads_and_validates() {
        let store_dir = tempfile::tempdir().unwrap();
        let store = Store::open(store_dir.path()).await.expect("open store");

        let entry = store
            .create_project("  My New Project  ")
            .await
            .expect("create project");
        assert_eq!(entry.name, "my-new-project");
        assert_eq!(entry.title, "My New Project");
        assert_eq!(entry.id.table.as_str(), "project");

        let stored = store
            .load_workspace(&entry.name)
            .await
            .expect("load created workspace");
        assert!(validate_workspace(&stored).is_empty());
        assert_eq!(count(&store, "project").await, 1);
        assert_eq!(count(&store, "board").await, 1);
        assert_eq!(count(&store, "revision").await, 2);

        let export_dir = tempfile::tempdir().unwrap();
        store
            .export_project(&entry.name, export_dir.path())
            .await
            .expect("export created project");
        let reloaded = load_project(export_dir.path()).expect("load exported project");
        let errors: Vec<_> = validate_workspace(&reloaded)
            .into_iter()
            .filter(|finding| finding.severity == Severity::Error)
            .collect();
        assert!(
            errors.is_empty(),
            "the exported created project validates cleanly: {errors:?}"
        );
        assert!(export_dir.path().join("project.json").is_file());
        assert!(export_dir.path().join("main.board.json").is_file());

        let duplicate = store.create_project("My New Project").await.unwrap_err();
        assert!(
            duplicate
                .to_string()
                .contains("project `my-new-project` already exists"),
            "unexpected duplicate error: {duplicate}"
        );
        assert!(store.create_project("!!!").await.is_err());
        assert_eq!(count(&store, "project").await, 1);
        assert_eq!(count(&store, "board").await, 1);

        store.close().await.expect("close store");
    }

    /// Round-trip: examples/hello_tabs_proto -> load -> ingest into a fresh
    /// store -> export to a temp dir -> load again -> compare documents per
    /// kind+id. Also asserts revisions were captured and that a second
    /// ingest updates rather than duplicates.
    #[tokio::test(flavor = "multi_thread")]
    async fn round_trip_hello_tabs() {
        let source = example_dir("hello_tabs_proto");
        let ws = load_project(&source).expect("load source workspace");

        let store_dir = tempfile::tempdir().unwrap();
        let store = Store::open(store_dir.path()).await.expect("open store");
        store.ingest_workspace(&ws).await.expect("ingest");

        // Revisions were captured: one per document on first ingest.
        // project + 2 boards + 2 frames + 1 theme = 6 documents.
        let rev_count: Vec<Json> =
            take0(store.db().query("SELECT count() FROM revision GROUP ALL"))
                .await
                .expect("count revisions");
        let n = rev_count
            .first()
            .and_then(|r| r.get("count"))
            .and_then(Json::as_i64)
            .unwrap_or(0);
        assert_eq!(n, 6, "expected 6 revision snapshots, got {n}");

        // Export and reload.
        let export_dir = tempfile::tempdir().unwrap();
        let ws2 = store
            .export_project("hello-tabs", export_dir.path())
            .await
            .expect("export");

        // Compare documents per kind+id (parsed Documents, not paths/bytes).
        let before = index_workspace(&ws);
        let after = index_workspace(&ws2);
        assert_eq!(
            before.len(),
            after.len(),
            "document count differs:\nbefore: {:?}\nafter: {:?}",
            before.keys().collect::<Vec<_>>(),
            after.keys().collect::<Vec<_>>()
        );
        for (key, doc) in &before {
            let other = after
                .get(key)
                .unwrap_or_else(|| panic!("missing {key} after round-trip"));
            assert_eq!(doc, other, "document {key} changed across round-trip");
        }

        // Second ingest of the same project updates rather than duplicates.
        store.ingest_workspace(&ws).await.expect("second ingest");
        for (table, expected) in [
            ("project", 1),
            ("board", 2),
            ("frame", 2),
            ("theme", 1),
            ("places", 4),
        ] {
            let rows: Vec<Json> = take0(
                store
                    .db()
                    .query(format!("SELECT count() FROM {table} GROUP ALL")),
            )
            .await
            .expect("count");
            let n = rows
                .first()
                .and_then(|r| r.get("count"))
                .and_then(Json::as_i64)
                .unwrap_or(0);
            assert_eq!(n, expected, "table {table} duplicated on second ingest");
        }
        // Revisions grew: every save appends a snapshot (6 more).
        let rev_count: Vec<Json> =
            take0(store.db().query("SELECT count() FROM revision GROUP ALL"))
                .await
                .expect("count revisions");
        let n = rev_count
            .first()
            .and_then(|r| r.get("count"))
            .and_then(Json::as_i64)
            .unwrap_or(0);
        assert_eq!(
            n, 12,
            "expected 12 revision snapshots after re-ingest, got {n}"
        );

        store.close().await.expect("close");
    }

    /// Component registry export round-trip (the decided convention,
    /// docs/ir-project.md section 6 "Export convention (decided)"): ingest
    /// splits the registry file into one `component` record per map entry;
    /// export rebuilds ONE `ComponentRegistry` document at the fixed
    /// conventional `components/registry.json` and sets `components_dir` on
    /// the exported `project.json`, so the exported project reloads with its
    /// components equal to the source's. No example fixture carries a
    /// registry, so the source workspace is constructed here from the IR
    /// JSON forms.
    #[tokio::test(flavor = "multi_thread")]
    async fn component_registry_export_round_trip() {
        // Source workspace: a project with one (empty) board — project
        // validation requires at least one listed board — whose
        // components_dir holds one registry file with two components: one
        // exercising a @props hole and metadata, one exercising the listed
        // opt-out flag.
        let source_dir = tempfile::tempdir().unwrap();
        let source = source_dir.path();
        std::fs::create_dir_all(source.join("components")).unwrap();
        std::fs::write(
            source.join("project.json"),
            r#"{ "Project": {
                "schema_version": "1.0.0",
                "meta": { "id": "app", "name": "App", "author": "a", "created": "2026-12-21", "updated": "2026-12-21" },
                "defaults": { "theme": "brand", "mode": "light" },
                "boards": ["main.board.json"],
                "components_dir": "components"
            } }"#,
        )
        .unwrap();
        std::fs::write(
            source.join("main.board.json"),
            r#"{ "Board": {
                "meta": { "id": "main" },
                "parent": { "project": "app" },
                "frames": []
            } }"#,
        )
        .unwrap();
        std::fs::write(
            source.join("components/registry.json"),
            r#"{ "ComponentRegistry": {
                "schema_version": "1.0.0",
                "components": {
                    "greeting": {
                        "title": "Greeting",
                        "description": "A labeled greeting line.",
                        "props_schema": { "name": "string" },
                        "root": { "id": "self", "type": "container",
                                  "children": [ { "id": "label", "type": "text",
                                                  "props": { "text": { "content": "@props.name" } } } ] }
                    },
                    "internal_badge": {
                        "listed": false,
                        "props_schema": {},
                        "root": { "id": "self", "type": "container" }
                    }
                }
            } }"#,
        )
        .unwrap();

        let ws = load_project(source).expect("load source workspace");
        assert_eq!(ws.registries.len(), 1);
        assert_eq!(ws.registries[0].1.components.len(), 2);

        let store_dir = tempfile::tempdir().unwrap();
        let store = Store::open(store_dir.path()).await.expect("open store");
        store.ingest_workspace(&ws).await.expect("ingest");
        // Ingest split the registry file into one record per map entry.
        assert_eq!(count(&store, "component").await, 2);

        let export_dir = tempfile::tempdir().unwrap();
        let ws2 = store
            .export_project("app", export_dir.path())
            .await
            .expect("export");

        // The exported project points components_dir at the fixed
        // conventional location and reloads exactly one registry from it.
        let project2 = ws2.project.as_ref().expect("exported project");
        assert_eq!(project2.components_dir.as_deref(), Some("components"));
        assert!(
            export_dir.path().join(EXPORTED_REGISTRY_FILE).is_file(),
            "the fixed conventional registry file was written"
        );
        assert_eq!(ws2.registries.len(), 1, "the exported registry reloads");

        // The components round-trip equal (map key -> Component), and so
        // does the registry envelope: every record agreed on the source
        // registry's schema_version, so it is reconstructed.
        assert_eq!(
            ws.registries[0].1, ws2.registries[0].1,
            "registry document changed across round-trip"
        );

        // No validation errors introduced by the change: the reloaded export
        // validates as cleanly as the source workspace.
        for (label, workspace) in [("source", &ws), ("exported", &ws2)] {
            let findings = validate_workspace(workspace);
            let errors: Vec<_> = findings
                .iter()
                .filter(|f| f.severity == Severity::Error)
                .collect();
            assert!(
                errors.is_empty(),
                "{label} workspace has validation errors: {errors:#?}"
            );
        }

        store.close().await.expect("close");
    }

    /// A frame's ThemeRef resolves to a record link on save and dereferences
    /// back to {name, mode} on read; an unknown theme is rejected; a
    /// referenced theme cannot be deleted (ON DELETE REJECT).
    #[tokio::test(flavor = "multi_thread")]
    async fn frame_theme_resolution_and_delete_reject() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).await.expect("open");
        store
            .save_project(&test_project("app"), vec![])
            .await
            .expect("project");
        store
            .save_theme("app", &test_theme("brand", "light"))
            .await
            .expect("theme");
        store
            .save_frame("app", &test_frame("login", "brand", "light"))
            .await
            .expect("frame");

        // Read back: the theme link dereferences to its {name, mode}.
        let frame = store
            .get_frame("app", "login")
            .await
            .expect("get frame")
            .expect("frame exists");
        assert_eq!(frame.id, "login");
        assert_eq!(frame.theme.name, "brand");
        assert_eq!(frame.theme.mode, "light");

        // A frame referencing an unknown (name, mode) theme is rejected.
        let err = store
            .save_frame("app", &test_frame("bad", "brand", "amoled"))
            .await
            .unwrap_err();
        assert!(
            matches!(err, StorageError::Data { .. }),
            "expected a resolution Data error, got {err:?}"
        );

        // ON DELETE REJECT: the referenced theme cannot be deleted.
        let err = store
            .delete_theme("app", "brand", "light")
            .await
            .unwrap_err();
        assert!(
            matches!(err, StorageError::Query { .. }),
            "expected the REJECT to surface as a query error, got {err:?}"
        );

        // Once the referencing frame is gone, the theme delete succeeds.
        store
            .delete_frame("app", "login")
            .await
            .expect("delete frame");
        store
            .delete_theme("app", "brand", "light")
            .await
            .expect("delete theme after frame removed");
        assert_eq!(count(&store, "theme").await, 0);

        store.close().await.expect("close");
    }

    /// Deleting a project cascades (ON DELETE CASCADE) to its boards, frames,
    /// themes and places edges — and is not blocked by the frame.theme REJECT.
    #[tokio::test(flavor = "multi_thread")]
    async fn project_delete_cascades() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).await.expect("open");
        store
            .save_project(&test_project("app"), vec![])
            .await
            .expect("project");
        store
            .save_theme("app", &test_theme("brand", "light"))
            .await
            .expect("theme");
        let frame_rid = store
            .save_frame("app", &test_frame("login", "brand", "light"))
            .await
            .expect("frame");
        let board_rid = store
            .save_board(&test_board("main", "app"))
            .await
            .expect("board");
        store
            .relate_place(
                &board_rid,
                &frame_rid,
                &test_placement("p1", "login.frame.json"),
            )
            .await
            .expect("relate");
        assert_eq!(count(&store, "places").await, 1);

        store
            .delete_project("app")
            .await
            .expect("delete project cascades");

        for table in ["project", "board", "frame", "theme", "places"] {
            assert_eq!(count(&store, table).await, 0, "table {table} not cascaded");
        }

        store.close().await.expect("close");
    }

    /// places edges: relate, list (by edge name), unrelate; and the ENFORCED
    /// relation rejects an edge to a non-existent frame.
    #[tokio::test(flavor = "multi_thread")]
    async fn places_relate_list_unrelate_and_enforced() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).await.expect("open");
        store
            .save_project(&test_project("app"), vec![])
            .await
            .expect("project");
        store
            .save_theme("app", &test_theme("brand", "light"))
            .await
            .expect("theme");
        let frame_rid = store
            .save_frame("app", &test_frame("login", "brand", "light"))
            .await
            .expect("frame");
        let board_rid = store
            .save_board(&test_board("main", "app"))
            .await
            .expect("board");

        // ENFORCED: an edge to a non-existent frame record is rejected.
        let bogus = RecordId::new("frame", "nonexistent");
        let err = store
            .relate_place(&board_rid, &bogus, &test_placement("bad", "x.frame.json"))
            .await
            .unwrap_err();
        assert!(
            matches!(err, StorageError::Query { .. }),
            "expected ENFORCED to reject a dangling frame, got {err:?}"
        );

        // Relate two placements; list emits them deterministically by name.
        store
            .relate_place(
                &board_rid,
                &frame_rid,
                &test_placement("b-place", "login.frame.json"),
            )
            .await
            .expect("relate b");
        store
            .relate_place(
                &board_rid,
                &frame_rid,
                &test_placement("a-place", "login.frame.json"),
            )
            .await
            .expect("relate a");
        let edges = store.list_places(&board_rid).await.expect("list");
        let names: Vec<&str> = edges
            .iter()
            .filter_map(|e| e.get("name"))
            .filter_map(Json::as_str)
            .collect();
        assert_eq!(names, vec!["a-place", "b-place"], "edges emit by name");

        // Unrelate removes the edge.
        store
            .unrelate_place(&board_rid, "a-place")
            .await
            .expect("unrelate");
        let edges = store.list_places(&board_rid).await.expect("list");
        assert_eq!(edges.len(), 1);
        assert_eq!(edges[0]["name"], "b-place");

        store.close().await.expect("close");
    }

    /// Component, design-system and asset-metadata CRUD round-trip through
    /// their records.
    #[tokio::test(flavor = "multi_thread")]
    async fn component_design_system_asset_crud() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).await.expect("open");
        store
            .save_project(&test_project("app"), vec![])
            .await
            .expect("project");

        // Component (application-wide unique by name).
        let component = test_component();
        store
            .save_component("app", "my_button", &component, None)
            .await
            .expect("save component");
        let (name, back) = store
            .get_component("my_button")
            .await
            .expect("get component")
            .expect("component exists");
        assert_eq!(name, "my_button");
        assert_eq!(back, component);

        // Design system (parent -> project).
        let ds = test_design_system("app");
        store
            .save_design_system(&ds)
            .await
            .expect("save design system");
        let back = store
            .get_design_system("app", "default")
            .await
            .expect("get design system")
            .expect("design system exists");
        assert_eq!(back, ds);

        // Asset registry metadata only (no byte handling).
        let asset = AssetRecord {
            name: "logo".into(),
            kind: "svg".into(),
            hash: "abc123".into(),
            mime: Some("image/svg+xml".into()),
            width: None,
            height: None,
            origin_path: Some("assets/logo.svg".into()),
        };
        store.save_asset("app", &asset).await.expect("save asset");
        let back = store
            .get_asset("app", "logo")
            .await
            .expect("get asset")
            .expect("asset exists");
        assert_eq!(back, asset);

        // Deletes.
        store
            .delete_component("my_button")
            .await
            .expect("delete component");
        assert!(
            store
                .get_component("my_button")
                .await
                .expect("get")
                .is_none()
        );
        store
            .delete_asset("app", "logo")
            .await
            .expect("delete asset");
        assert!(store.get_asset("app", "logo").await.expect("get").is_none());

        store.close().await.expect("close");
    }

    /// Revision versions are monotonic per document across saves.
    #[tokio::test(flavor = "multi_thread")]
    async fn revision_version_monotonic_per_document() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).await.expect("open");
        store
            .save_project(&test_project("app"), vec![])
            .await
            .expect("project");
        store
            .save_theme("app", &test_theme("brand", "light"))
            .await
            .expect("theme");
        let frame = test_frame("login", "brand", "light");
        let rid = store.save_frame("app", &frame).await.expect("save frame");
        let mut updated = frame.clone();
        updated.title = Some("Login".into());
        store
            .save_frame("app", &updated)
            .await
            .expect("re-save frame");

        let revs = store.list_revisions(&rid).await.expect("list revisions");
        let versions: Vec<i64> = revs
            .iter()
            .filter_map(|r| r.get("version"))
            .filter_map(Json::as_i64)
            .collect();
        assert_eq!(versions, vec![1, 2], "versions are monotonic per document");

        store.close().await.expect("close");
    }

    /// Number fidelity through the store: `IrValue` distinguishes `Int` from
    /// `Float` for diffing (`1.0` != `1`), so a whole-number float must not
    /// come back as an integer. Pins that the flexible body objects survive
    /// the record round-trip with their number kinds intact.
    #[tokio::test(flavor = "multi_thread")]
    async fn number_fidelity_int_vs_float_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).await.expect("open");
        store
            .save_project(&test_project("app"), vec![])
            .await
            .expect("project");
        store
            .save_theme("app", &test_theme("brand", "light"))
            .await
            .expect("theme");
        let doc = Document::from_json(
            r#"{"Frame":{"id":"nums","theme":{"name":"brand","mode":"light"},"viewport":{"preset":"desktop"},
                "state":{"ratio":{"type":"number","default":1.5},"whole":{"type":"number","default":3.0},"count":{"type":"number","default":3}},
                "root":{"id":"root","type":"page"}}}"#,
        )
        .unwrap();
        let Document::Frame(frame) = doc else {
            panic!("expected Frame")
        };
        let frame = *frame;
        // Sanity: the fixture really holds one Int and two distinct Floats.
        assert_eq!(frame.state["count"].default, crate::values::IrValue::Int(3));
        assert_eq!(
            frame.state["whole"].default,
            crate::values::IrValue::Float(3.0)
        );
        assert_eq!(
            frame.state["ratio"].default,
            crate::values::IrValue::Float(1.5)
        );

        store.save_frame("app", &frame).await.expect("save frame");
        let back = store
            .get_frame("app", "nums")
            .await
            .expect("get frame")
            .expect("frame exists");
        assert_eq!(frame, back, "Int must stay Int and Float must stay Float");

        store.close().await.expect("close");
    }

    /// Phase 3b-1: load_workspace reconstructs the in-memory Workspace from
    /// the records — the inverse of ingest, without writing files. The
    /// reconstructed workspace validates with zero Error-severity findings
    /// and matches the filesystem-loaded workspace document for document
    /// (per kind+id, the round_trip_hello_tabs comparison), keyed by the
    /// flatten-convention path names.
    #[tokio::test(flavor = "multi_thread")]
    async fn load_workspace_reconstructs_the_filesystem_workspace() {
        let source = example_dir("hello_tabs_proto");
        let ws = load_project(&source).expect("load source workspace");

        let store_dir = tempfile::tempdir().unwrap();
        let store = Store::open(store_dir.path()).await.expect("open store");
        store.ingest_workspace(&ws).await.expect("ingest");

        let loaded = store
            .load_workspace("hello-tabs")
            .await
            .expect("load_workspace");

        // Zero Error-severity findings.
        let findings = validate_workspace(&loaded);
        let errors: Vec<_> = findings
            .iter()
            .filter(|f| f.severity == Severity::Error)
            .collect();
        assert!(
            errors.is_empty(),
            "reconstructed workspace has validation errors: {errors:#?}"
        );

        // Workspace keys are the flatten convention names; hello_tabs_proto
        // already uses the flatten layout, so the keys match exactly.
        let board_keys: Vec<&String> = loaded.boards.iter().map(|(k, _)| k).collect();
        let src_board_keys: Vec<&String> = ws.boards.iter().map(|(k, _)| k).collect();
        assert_eq!(board_keys, src_board_keys, "board path keys differ");
        let frame_keys: Vec<&String> = loaded.frames.iter().map(|(k, _)| k).collect();
        let src_frame_keys: Vec<&String> = ws.frames.iter().map(|(k, _)| k).collect();
        assert_eq!(frame_keys, src_frame_keys, "frame path keys differ");

        // Documents match per kind+id (the round_trip_hello_tabs comparison).
        let before = index_workspace(&ws);
        let after = index_workspace(&loaded);
        assert_eq!(
            before.len(),
            after.len(),
            "document count differs:\nbefore: {:?}\nafter: {:?}",
            before.keys().collect::<Vec<_>>(),
            after.keys().collect::<Vec<_>>()
        );
        for (key, doc) in &before {
            let other = after
                .get(key)
                .unwrap_or_else(|| panic!("missing {key} after load_workspace"));
            assert_eq!(doc, other, "document {key} changed across load_workspace");
        }

        // No component records -> no components_dir and no registries.
        assert_eq!(
            loaded
                .project
                .as_ref()
                .and_then(|p| p.components_dir.as_deref()),
            None
        );
        assert!(loaded.registries.is_empty());

        // An unknown project is a Data error.
        let err = store.load_workspace("no-such-project").await.unwrap_err();
        assert!(
            matches!(err, StorageError::Data { .. }),
            "expected a Data error for an unknown project, got {err:?}"
        );

        store.close().await.expect("close");
    }

    /// Phase 3b-1: list_placements_for_frame returns exactly the edges
    /// pointing at the frame, with the correct board endpoints (the
    /// <-places reverse lookup for live-update affected-set resolution);
    /// the record-id getters reconstruct the same documents the
    /// filesystem loaded and the name-based getters return.
    #[tokio::test(flavor = "multi_thread")]
    async fn list_placements_for_frame_returns_the_incoming_edges() {
        let source = example_dir("hello_tabs_proto");
        let ws = load_project(&source).expect("load source workspace");

        let store_dir = tempfile::tempdir().unwrap();
        let store = Store::open(store_dir.path()).await.expect("open store");
        store.ingest_workspace(&ws).await.expect("ingest");

        let hello_frame = rid_of(&store, "frame", "hello").await;
        let list_frame = rid_of(&store, "frame", "list").await;
        let hello_board = rid_of(&store, "board", "hello").await;
        let list_board = rid_of(&store, "board", "list").await;

        // The hello frame is placed by the hello board only: exactly its two
        // edges, emitted by edge name, with the hello board endpoint.
        let edges = store
            .list_placements_for_frame(&hello_frame)
            .await
            .expect("list placements");
        assert_eq!(edges.len(), 2, "expected exactly the hello frame's edges");
        let names: Vec<&str> = edges
            .iter()
            .filter_map(|e| e.edge.get("name"))
            .filter_map(Json::as_str)
            .collect();
        assert_eq!(
            names,
            vec!["hello-mobile", "hello-watch"],
            "edges emit by name"
        );
        for edge in &edges {
            assert_eq!(edge.board, hello_board, "wrong board endpoint");
            assert!(
                edge.edge.get("in").is_none(),
                "the board endpoint is broken out of the edge data"
            );
            assert!(
                edge.edge.get("position").is_some(),
                "the edge data carries the placement position"
            );
        }

        // The list frame's edges point at the list board, not the hello
        // board.
        let edges = store
            .list_placements_for_frame(&list_frame)
            .await
            .expect("list placements");
        assert_eq!(edges.len(), 2);
        for edge in &edges {
            assert_eq!(edge.board, list_board, "wrong board endpoint");
        }

        // A record id no edge points at yields no edges.
        let bogus = RecordId::new("frame", "nonexistent");
        assert!(
            store
                .list_placements_for_frame(&bogus)
                .await
                .expect("list placements")
                .is_empty()
        );

        // The record-id getters reconstruct the same documents the
        // filesystem loaded.
        let frame = store
            .get_frame_by_record_id(&hello_frame)
            .await
            .expect("get frame by record id")
            .expect("frame exists");
        let src_frame = &ws
            .frames
            .iter()
            .find(|(path, _)| path == "hello.frame.json")
            .expect("source frame")
            .1;
        assert_eq!(&frame, src_frame, "frame rebuilt by record id differs");
        assert_eq!(
            store
                .get_frame("hello-tabs", "hello")
                .await
                .expect("get frame")
                .expect("frame exists"),
            frame,
            "record-id and name-based getters disagree"
        );

        let board = store
            .get_board_by_record_id(&hello_board)
            .await
            .expect("get board by record id")
            .expect("board exists");
        let src_board = &ws
            .boards
            .iter()
            .find(|(path, _)| path == "hello.board.json")
            .expect("source board")
            .1;
        assert_eq!(&board, src_board, "board rebuilt by record id differs");

        // Unknown record ids read as None.
        assert!(
            store
                .get_frame_by_record_id(&bogus)
                .await
                .expect("get frame by record id")
                .is_none()
        );
        assert!(
            store
                .get_board_by_record_id(&RecordId::new("board", "nonexistent"))
                .await
                .expect("get board by record id")
                .is_none()
        );

        store.close().await.expect("close");
    }

    /// Phase 3b-1: list_projects reflects the ingested projects (the canvas
    /// project picker), ordered by name, with the record id each live event
    /// carries.
    #[tokio::test(flavor = "multi_thread")]
    async fn list_projects_reflects_ingested_projects() {
        let store_dir = tempfile::tempdir().unwrap();
        let store = Store::open(store_dir.path()).await.expect("open store");
        assert!(store.list_projects().await.expect("list").is_empty());

        let source = example_dir("hello_tabs_proto");
        let ws = load_project(&source).expect("load source workspace");
        store.ingest_workspace(&ws).await.expect("ingest");
        store
            .save_project(&test_project("aaa"), vec![])
            .await
            .expect("save second project");

        let projects = store.list_projects().await.expect("list projects");
        let names: Vec<&str> = projects.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, vec!["aaa", "hello-tabs"], "ordered by name");
        assert_eq!(projects[0].title, "Test");
        assert_eq!(projects[1].title, "Hello Tabs");
        assert_eq!(
            projects[1].id,
            rid_of(&store, "project", "hello-tabs").await,
            "the entry id is the project record id"
        );

        store.close().await.expect("close");
    }

    /// Phase 3b-1: a workspace with components loads with its registry
    /// present at the fixed conventional key and `components_dir`
    /// reconstructed on the project (the same reconstruction export
    /// writes). The source is built from IR JSON forms like
    /// component_registry_export_round_trip (no example carries a
    /// registry).
    #[tokio::test(flavor = "multi_thread")]
    async fn load_workspace_reconstructs_the_component_registry() {
        let source_dir = tempfile::tempdir().unwrap();
        let source = source_dir.path();
        std::fs::create_dir_all(source.join("components")).unwrap();
        std::fs::write(
            source.join("project.json"),
            r#"{ "Project": {
                "schema_version": "1.0.0",
                "meta": { "id": "app", "name": "App", "author": "a", "created": "2026-12-21", "updated": "2026-12-21" },
                "defaults": { "theme": "brand", "mode": "light" },
                "boards": ["main.board.json"],
                "components_dir": "components"
            } }"#,
        )
        .unwrap();
        std::fs::write(
            source.join("main.board.json"),
            r#"{ "Board": {
                "meta": { "id": "main" },
                "parent": { "project": "app" },
                "frames": []
            } }"#,
        )
        .unwrap();
        std::fs::write(
            source.join("components/registry.json"),
            r#"{ "ComponentRegistry": {
                "schema_version": "1.0.0",
                "components": {
                    "greeting": {
                        "title": "Greeting",
                        "props_schema": { "name": "string" },
                        "root": { "id": "self", "type": "container",
                                  "children": [ { "id": "label", "type": "text",
                                                  "props": { "text": { "content": "@props.name" } } } ] }
                    },
                    "internal_badge": {
                        "listed": false,
                        "props_schema": {},
                        "root": { "id": "self", "type": "container" }
                    }
                }
            } }"#,
        )
        .unwrap();

        let ws = load_project(source).expect("load source workspace");
        let store_dir = tempfile::tempdir().unwrap();
        let store = Store::open(store_dir.path()).await.expect("open store");
        store.ingest_workspace(&ws).await.expect("ingest");

        let loaded = store.load_workspace("app").await.expect("load_workspace");

        // components_dir reconstructed on the project (set after mapping).
        assert_eq!(
            loaded
                .project
                .as_ref()
                .and_then(|p| p.components_dir.as_deref()),
            Some("components"),
            "components_dir reconstructed"
        );
        // One registry at the fixed conventional key, equal to the source's
        // (the records agreed on the registry's schema_version, so the
        // envelope is reconstructed too).
        assert_eq!(loaded.registries.len(), 1, "one reconstructed registry");
        assert_eq!(loaded.registries[0].0, EXPORTED_REGISTRY_FILE);
        assert_eq!(loaded.registries[0].0, ws.registries[0].0, "same key");
        assert_eq!(
            ws.registries[0].1, loaded.registries[0].1,
            "registry document changed across load_workspace"
        );

        // The whole workspace validates cleanly and matches the source per
        // kind+id.
        let findings = validate_workspace(&loaded);
        let errors: Vec<_> = findings
            .iter()
            .filter(|f| f.severity == Severity::Error)
            .collect();
        assert!(
            errors.is_empty(),
            "reconstructed workspace has validation errors: {errors:#?}"
        );
        let before = index_workspace(&ws);
        let after = index_workspace(&loaded);
        assert_eq!(
            before.len(),
            after.len(),
            "document count differs:\nbefore: {:?}\nafter: {:?}",
            before.keys().collect::<Vec<_>>(),
            after.keys().collect::<Vec<_>>()
        );
        for (key, doc) in &before {
            let other = after
                .get(key)
                .unwrap_or_else(|| panic!("missing {key} after load_workspace"));
            assert_eq!(doc, other, "document {key} changed across load_workspace");
        }

        store.close().await.expect("close");
    }
    /// Phase 3b-2: the by-record-id getters read back the same documents
    /// the name-based getters return, the places-edge getter breaks out
    /// both endpoints, and unknown record ids read as None.
    #[tokio::test(flavor = "multi_thread")]
    async fn by_record_id_getters_read_back_the_same_documents() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).await.expect("open");
        store
            .save_project(&test_project("app"), vec![])
            .await
            .expect("project");
        store
            .save_theme("app", &test_theme("brand", "light"))
            .await
            .expect("theme");
        let frame_rid = store
            .save_frame("app", &test_frame("login", "brand", "light"))
            .await
            .expect("frame");
        let board_rid = store
            .save_board(&test_board("main", "app"))
            .await
            .expect("board");
        let edge_rid = store
            .relate_place(
                &board_rid,
                &frame_rid,
                &test_placement("p1", "login.frame.json"),
            )
            .await
            .expect("relate");

        // The places edge by its record id: both endpoints broken out, the
        // edge data keeping name/position for placement_from_edge.
        let edge = store
            .get_place_edge_by_record_id(&edge_rid)
            .await
            .expect("get edge")
            .expect("edge exists");
        assert_eq!(edge.id, edge_rid);
        assert_eq!(edge.board, board_rid);
        assert_eq!(edge.frame, frame_rid);
        assert_eq!(edge.edge.get("name").and_then(Json::as_str), Some("p1"));
        assert!(edge.edge.get("position").is_some());
        assert!(edge.edge.get("in").is_none(), "in is broken out");
        assert!(edge.edge.get("out").is_none(), "out is broken out");
        let placement = mapping::placement_from_edge(
            edge.edge.as_object().expect("object"),
            "login.frame.json".to_string(),
        )
        .expect("placement rebuilds from the edge data");
        assert_eq!(placement, test_placement("p1", "login.frame.json"));

        // Theme and project by record id agree with the name-based getters.
        let theme_rid = rid_of(&store, "theme", "brand").await;
        let by_id = store
            .get_theme_by_record_id(&theme_rid)
            .await
            .expect("get theme by id")
            .expect("theme exists");
        assert_eq!(
            by_id,
            store
                .get_theme("app", "brand", "light")
                .await
                .expect("get theme")
                .expect("theme exists")
        );
        let project_rid = rid_of(&store, "project", "app").await;
        let by_id = store
            .get_project_by_record_id(&project_rid)
            .await
            .expect("get project by id")
            .expect("project exists");
        assert_eq!(
            by_id,
            store
                .get_project("app")
                .await
                .expect("get project")
                .expect("project exists")
        );

        // Unknown record ids read as None.
        let bogus = RecordId::new("places", "nonexistent");
        assert!(
            store
                .get_place_edge_by_record_id(&bogus)
                .await
                .expect("get edge")
                .is_none()
        );
        assert!(
            store
                .get_theme_by_record_id(&RecordId::new("theme", "nonexistent"))
                .await
                .expect("get theme")
                .is_none()
        );
        assert!(
            store
                .get_project_by_record_id(&RecordId::new("project", "nonexistent"))
                .await
                .expect("get project")
                .is_none()
        );

        store.close().await.expect("close");
    }

    /// Phase 3b-2: record_index returns every record id of the project with
    /// its short id — the rows the canvas builds its RecordIndex from —
    /// including the places edges with both endpoints.
    #[tokio::test(flavor = "multi_thread")]
    async fn record_index_lists_the_projects_record_ids() {
        let source = example_dir("hello_tabs_proto");
        let ws = load_project(&source).expect("load source workspace");
        let store_dir = tempfile::tempdir().unwrap();
        let store = Store::open(store_dir.path()).await.expect("open store");
        store.ingest_workspace(&ws).await.expect("ingest");

        let records = store
            .record_index("hello-tabs")
            .await
            .expect("record index");
        assert_eq!(records.project_name, "hello-tabs");
        assert_eq!(
            records.project,
            rid_of(&store, "project", "hello-tabs").await
        );
        let board_names: Vec<&str> = records.boards.iter().map(|(_, n)| n.as_str()).collect();
        assert_eq!(board_names, vec!["hello", "list"]);
        let frame_names: Vec<&str> = records.frames.iter().map(|(_, n)| n.as_str()).collect();
        assert_eq!(frame_names, vec!["hello", "list"]);
        assert_eq!(records.themes.len(), 1);
        assert_eq!(records.themes[0].1, "brand");
        assert_eq!(records.themes[0].2, "light");
        // Four placements in the fixture, each with both endpoints broken
        // out and the placement name in the edge data.
        assert_eq!(records.placements.len(), 4);
        for edge in &records.placements {
            assert!(
                records.boards.iter().any(|(rid, _)| rid == &edge.board),
                "edge board endpoint is one of the project's boards"
            );
            assert!(
                records.frames.iter().any(|(rid, _)| rid == &edge.frame),
                "edge frame endpoint is one of the project's frames"
            );
            assert!(edge.edge.get("name").is_some(), "edge data keeps the name");
            assert!(edge.edge.get("in").is_none());
            assert!(edge.edge.get("out").is_none());
        }
        // No component records in this fixture.
        assert!(records.components.is_empty());

        // An unknown project is a Data error.
        let err = store.record_index("no-such-project").await.unwrap_err();
        assert!(
            matches!(err, StorageError::Data { .. }),
            "expected a Data error for an unknown project, got {err:?}"
        );

        store.close().await.expect("close");
    }

    /// Phase 3b-2: record_owner resolves the owning project record id and
    /// the name field through each table's ownership link — including the
    /// two-hop places edge (in -> board -> parent) — and returns None for
    /// missing records.
    #[tokio::test(flavor = "multi_thread")]
    async fn record_owner_resolves_through_the_ownership_links() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).await.expect("open");
        store
            .save_project(&test_project("app"), vec![])
            .await
            .expect("project");
        store
            .save_theme("app", &test_theme("brand", "light"))
            .await
            .expect("theme");
        let frame_rid = store
            .save_frame("app", &test_frame("login", "brand", "light"))
            .await
            .expect("frame");
        let board_rid = store
            .save_board(&test_board("main", "app"))
            .await
            .expect("board");
        let edge_rid = store
            .relate_place(
                &board_rid,
                &frame_rid,
                &test_placement("p1", "login.frame.json"),
            )
            .await
            .expect("relate");
        let project_rid = rid_of(&store, "project", "app").await;

        for (table, record, expected_name) in [
            ("project", project_rid.clone(), "app"),
            ("board", board_rid.clone(), "main"),
            ("frame", frame_rid.clone(), "login"),
            ("theme", rid_of(&store, "theme", "brand").await, "brand"),
            ("places", edge_rid.clone(), "p1"),
        ] {
            let (owner, name) = store
                .record_owner(table, &record)
                .await
                .expect("record owner")
                .unwrap_or_else(|| panic!("{table} record exists"));
            assert_eq!(owner, project_rid, "{table} owner is the project");
            assert_eq!(name, expected_name, "{table} name field");
        }

        // A missing record reads as None; an unknown table is a Data error.
        assert!(
            store
                .record_owner("frame", &RecordId::new("frame", "nonexistent"))
                .await
                .expect("record owner")
                .is_none()
        );
        let err = store
            .record_owner("revision", &RecordId::new("revision", "r1"))
            .await
            .unwrap_err();
        assert!(
            matches!(err, StorageError::Data { .. }),
            "expected a Data error for an unowned table, got {err:?}"
        );

        store.close().await.expect("close");
    }
}
