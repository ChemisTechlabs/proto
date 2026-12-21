//! The MCP tool surface of the in-process server (Phase 4,
//! ChemisTechlabs/proto#5).
//!
//! Ten tools over the storage layer (src/storage/crud.rs). The server shares
//! the app's one [`Store`]; every tool
//! body runs on the MCP server's own runtime and spawns its store work on
//! the store's dedicated runtime through `on_store` — the pattern
//! src/canvas/live_bridge.rs documents for store work out of the UI
//! executor.
//!
//! ## Conventions
//!
//! - **Short ids at the tool boundary.** Tools identify projects, boards,
//!   frames and placements by their short ids (the store's `name` fields),
//!   never by generated record ids: the `list_*` tools return short ids and
//!   the other tools take them. Record ids stay a storage-internal concern
//!   (they appear in write confirmations for traceability only).
//! - **Document content in, document content out.** `get_frame` and
//!   `get_board` return the IR document content — the value inside the
//!   `{"Frame": ...}` / `{"Board": ...}` root tag of the file form — and
//!   `save_frame` takes the same shape, so an agent read-modify-write
//!   round-trips without re-tagging. `list_placements` returns placements
//!   with the frame reference as the short id (the file-name form
//!   `<name>.frame.json` stripped — the exact inverse of the flatten
//!   mapping), which is the form `get_frame` takes.
//! - **Errors are tool errors, never panics.** Lookup failures, storage
//!   failures and invalid references map to MCP tool errors
//!   (`isError: true`) with clear messages. Malformed arguments likewise
//!   surface as a tool error carrying the deserialization message (rmcp's
//!   router converts argument-deserialization failures into
//!   `CallToolResult::error` so the caller sees them); unknown tools are a
//!   protocol error (JSON-RPC `invalid params: tool not found`).
//!
//! ## The tools
//!
//! | tool | kind | semantics |
//! | --- | --- | --- |
//! | `create_project` | write | create an EMPTY project from a title (project root + default `main` board) through the shared storage creation path |
//! | `list_projects` | read | every project, ordered by name: short id + title |
//! | `get_frame` | read | a frame's IR content by project + frame short id |
//! | `save_frame` | write | full-document frame upsert (with revision snapshot); raises the live event that repaints a running canvas |
//! | `list_boards` | read | a project's board short ids in menu order |
//! | `get_board` | read | a board's IR content, placements included |
//! | `list_placements` | read | a board's placements with positions and overrides |
//! | `relate_place` | write | create/move a placement edge (position + optional viewport/mode/state overrides) |
//! | `unrelate_place` | write | remove a placement edge |
//! | `list_themes` | read | a project's themes as `(name, mode)` pairs, sorted |

use std::future::Future;
use std::sync::Arc;

use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock, Implementation, ServerCapabilities, ServerConfig};
use rmcp::{ServerHandler, tool, tool_handler, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value as Json, json};
use surrealdb::types::{RecordId, ToSql};

use crate::document::{Frame, Placement};
use crate::storage::crud::ProjectRecords;
use crate::storage::{StorageError, Store, mapping};

// ---------------------------------------------------------------------------
// Tool input schemas (explicit JSON Schema, derived from these structs)
// ---------------------------------------------------------------------------

/// Arguments of `create_project`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateProjectRequest {
    /// The display title. The project short id (slug) is derived from it by
    /// the shared storage creation path.
    pub title: String,
}

/// Arguments of `get_frame`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GetFrameRequest {
    /// The project short id (`list_projects` returns them).
    pub project: String,
    /// The frame short id (the frame's `id` field).
    pub frame: String,
}

/// Arguments of `save_frame`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SaveFrameRequest {
    /// The project short id (`list_projects` returns them).
    pub project: String,
    /// The frame IR document content — the value inside the `{"Frame": ...}`
    /// root tag of the `.frame.json` file form. `frame.id` is the frame
    /// short id; the save upserts by (project, id).
    pub frame: Frame,
}

/// Arguments of `list_boards` and `list_themes`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectRequest {
    /// The project short id (`list_projects` returns them).
    pub project: String,
}

/// Arguments of `get_board` and `list_placements`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BoardRequest {
    /// The project short id.
    pub project: String,
    /// The board short id (`list_boards` returns them, in menu order).
    pub board: String,
}

/// The placement data of `relate_place`: everything a `places` edge carries.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlacementInput {
    /// Short placement id, unique within the board (`login-desktop`).
    /// Relating an existing id moves that placement (upsert).
    pub id: String,
    /// `(x, y)` offset on the absolute board canvas, in px.
    pub position: crate::values::Position,
    /// Optional viewport override (selects, never declares): a
    /// `{ "preset": "desktop" }` or `{ "width": w, "height": h }` object.
    #[serde(default)]
    pub viewport: Option<crate::values::Viewport>,
    /// Optional theme-mode override.
    #[serde(default)]
    pub mode: Option<String>,
    /// Optional named frame state to preview.
    #[serde(default)]
    pub state: Option<String>,
}

/// Arguments of `relate_place`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RelatePlaceRequest {
    /// The project short id.
    pub project: String,
    /// The board short id (the edge's `in` endpoint).
    pub board: String,
    /// The frame short id (the edge's `out` endpoint).
    pub frame: String,
    /// The placement data (id, position, optional overrides).
    pub placement: PlacementInput,
}

/// Arguments of `unrelate_place`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UnrelatePlaceRequest {
    /// The project short id.
    pub project: String,
    /// The board short id.
    pub board: String,
    /// The placement short id (the edge's `name`).
    pub placement: String,
}

// ---------------------------------------------------------------------------
// Result helpers
// ---------------------------------------------------------------------------

/// One tool success carrying `value` as pretty JSON text content.
fn json_result<T: serde::Serialize>(value: &T) -> CallToolResult {
    match serde_json::to_string_pretty(value) {
        Ok(text) => CallToolResult::success(vec![ContentBlock::text(text)]),
        Err(error) => tool_error(format!("cannot serialize the tool result: {error}")),
    }
}

/// One tool error — an MCP `isError` result with a caller-visible message
/// (rmcp's `CallToolResult::error` contract: domain failures are tool
/// errors, not protocol errors).
fn tool_error(message: impl Into<String>) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(message.into())])
}

/// A lookup failure inside a tool, through the same [`StorageError::Data`]
/// channel the CRUD layer uses for its own not-found errors.
fn not_found(message: impl Into<String>) -> StorageError {
    StorageError::Data {
        message: message.into(),
    }
}

/// Run one store operation on the store's dedicated runtime and map both
/// failure layers to a tool error.
///
/// The HTTP server runs on its own runtime (src/mcp/mod.rs); every store
/// call is spawned on the store's runtime and awaited through the
/// runtime-agnostic `JoinHandle` — the exact pattern
/// src/canvas/live_bridge.rs documents. The GPUI executor is never
/// involved, and no `block_on` exists anywhere.
async fn on_store<T, Fut>(
    store: &Arc<Store>,
    op: impl FnOnce(Arc<Store>) -> Fut + Send + 'static,
) -> Result<T, CallToolResult>
where
    Fut: Future<Output = Result<T, StorageError>> + Send + 'static,
    T: Send + 'static,
{
    let store = Arc::clone(store);
    // An owned runtime handle, so no borrow of `store` crosses the spawn
    // (the same handle clone src/storage/live.rs holds).
    let runtime = store.runtime().handle().clone();
    match runtime.spawn(async move { op(store).await }).await {
        Ok(result) => result.map_err(|error| tool_error(error.to_string())),
        Err(join) => Err(tool_error(format!("the store task failed: {join}"))),
    }
}

/// Resolve a board short name to its record id through the project's record
/// index.
fn board_rid<'a>(
    index: &'a ProjectRecords,
    project: &str,
    board: &str,
) -> Result<&'a RecordId, StorageError> {
    index
        .boards
        .iter()
        .find(|(_, name)| name == board)
        .map(|(rid, _)| rid)
        .ok_or_else(|| not_found(format!("board `{board}` not found in project `{project}`")))
}

/// Resolve a frame short name to its record id through the project's record
/// index.
fn frame_rid<'a>(
    index: &'a ProjectRecords,
    project: &str,
    frame: &str,
) -> Result<&'a RecordId, StorageError> {
    index
        .frames
        .iter()
        .find(|(_, name)| name == frame)
        .map(|(rid, _)| rid)
        .ok_or_else(|| not_found(format!("frame `{frame}` not found in project `{project}`")))
}

/// The short board name behind a flatten file name (`hello.board.json` ->
/// `hello`) — the exact inverse of [`mapping::board_file_name`] (suffix
/// stripping removes only the last occurrence, so it inverts for every
/// name).
fn board_name_from_file_name(file_name: &str) -> &str {
    file_name.strip_suffix(".board.json").unwrap_or(file_name)
}

/// The short frame name behind a flatten file name (`hello.frame.json` ->
/// `hello`) — the exact inverse of [`mapping::frame_file_name`].
fn frame_name_from_file_name(file_name: &str) -> &str {
    file_name.strip_suffix(".frame.json").unwrap_or(file_name)
}

/// One placement as tool-output JSON: the IR shape with the frame reference
/// as the short id (the form `get_frame` takes) instead of the flatten file
/// name.
fn placement_json(placement: &Placement) -> Json {
    let mut object = serde_json::Map::new();
    object.insert("id".into(), json!(placement.id));
    object.insert(
        "frame".into(),
        json!(frame_name_from_file_name(&placement.frame)),
    );
    object.insert("position".into(), json!(placement.position));
    if let Some(viewport) = &placement.viewport {
        object.insert("viewport".into(), json!(viewport));
    }
    if let Some(mode) = &placement.mode {
        object.insert("mode".into(), json!(mode));
    }
    if let Some(state) = &placement.state {
        object.insert("state".into(), json!(state));
    }
    Json::Object(object)
}

// ---------------------------------------------------------------------------
// The handler
// ---------------------------------------------------------------------------

/// The MCP request handler: one instance per client session, every instance
/// sharing the app's one [`Store`].
#[derive(Clone)]
pub struct ProtoMcp {
    /// The app's existing store — shared, never a second open of the engine
    /// directory (SurrealKV's exclusive lock forbids one anyway).
    store: Arc<Store>,
    /// The tool router the `#[tool]` methods build.
    tool_router: ToolRouter<Self>,
}

impl ProtoMcp {
    /// Build a handler over the app's existing store.
    pub fn new(store: Arc<Store>) -> Self {
        Self {
            store,
            tool_router: Self::tool_router(),
        }
    }
}

#[tool_router]
impl ProtoMcp {
    #[tool(
        description = "Create a new EMPTY project from a display title through the same storage creation path as the canvas. The project short id is derived from the title. The new project contains its project root and one default empty board (`main`, title `Main`); no frames or themes are created. Returns the short id, title and record id. An existing derived short id or a title with no ASCII letters or digits is a tool error."
    )]
    async fn create_project(
        &self,
        Parameters(request): Parameters<CreateProjectRequest>,
    ) -> CallToolResult {
        let title = request.title;
        match on_store(&self.store, move |store| async move {
            store.create_project(&title).await
        })
        .await
        {
            Ok(entry) => json_result(&json!({
                "created": {
                    "name": entry.name,
                    "title": entry.title,
                    "record_id": entry.id.to_sql(),
                }
            })),
            Err(error) => error,
        }
    }

    #[tool(
        description = "List every project in the embedded store, ordered by name. Returns each project's short name (the `project` argument the other tools take) and its display title."
    )]
    async fn list_projects(&self) -> CallToolResult {
        match on_store(
            &self.store,
            |store| async move { store.list_projects().await },
        )
        .await
        {
            Ok(projects) => json_result(&json!({
                "projects": projects
                    .iter()
                    .map(|entry| json!({ "name": entry.name, "title": entry.title }))
                    .collect::<Vec<_>>(),
            })),
            Err(error) => error,
        }
    }

    #[tool(
        description = "Read a frame by project + frame short id. Returns the frame's IR document content as JSON — the value inside the {\"Frame\": ...} root tag of the .frame.json file form."
    )]
    async fn get_frame(&self, Parameters(request): Parameters<GetFrameRequest>) -> CallToolResult {
        let project = request.project;
        let frame = request.frame;
        let (project2, frame2) = (project.clone(), frame.clone());
        match on_store(&self.store, move |store| async move {
            store.get_frame(&project2, &frame2).await?.ok_or_else(|| {
                not_found(format!(
                    "frame `{frame2}` not found in project `{project2}`"
                ))
            })
        })
        .await
        {
            Ok(frame) => json_result(&frame),
            Err(error) => error,
        }
    }

    #[tool(
        description = "Save a frame (full-document upsert by project + frame id) through the store's CRUD layer, including its revision snapshot. `frame` is the IR document content (the value inside the {\"Frame\": ...} root tag); `frame.id` is the frame short id. In a running canvas this write raises a live event and repaints the affected boards."
    )]
    async fn save_frame(
        &self,
        Parameters(request): Parameters<SaveFrameRequest>,
    ) -> CallToolResult {
        let project = request.project;
        let frame = request.frame;
        let frame_id = frame.id.clone();
        let project2 = project.clone();
        match on_store(&self.store, move |store| async move {
            let rid = store.save_frame(&project2, &frame).await?;
            Ok(rid)
        })
        .await
        {
            Ok(rid) => json_result(&json!({
                "saved": {
                    "project": project,
                    "frame": frame_id,
                    "record_id": rid.to_sql(),
                }
            })),
            Err(error) => error,
        }
    }

    #[tool(
        description = "List a project's boards in menu order. Returns board short ids (the `board` argument get_board, list_placements, relate_place and unrelate_place take)."
    )]
    async fn list_boards(&self, Parameters(request): Parameters<ProjectRequest>) -> CallToolResult {
        let project = request.project;
        let project2 = project.clone();
        match on_store(&self.store, move |store| async move {
            let document = store
                .get_project(&project2)
                .await?
                .ok_or_else(|| not_found(format!("project `{project2}` not found")))?;
            // project.boards is the menu order, in flatten file-name form.
            Ok(document
                .boards
                .iter()
                .map(|file| board_name_from_file_name(file).to_string())
                .collect::<Vec<_>>())
        })
        .await
        {
            Ok(boards) => json_result(&json!({ "project": project, "boards": boards })),
            Err(error) => error,
        }
    }

    #[tool(
        description = "Read a board by project + board short id. Returns the board's IR document content as JSON — the value inside the {\"Board\": ...} root tag — placements included (their `frame` references in the flatten file-name form)."
    )]
    async fn get_board(&self, Parameters(request): Parameters<BoardRequest>) -> CallToolResult {
        let project = request.project;
        let board = request.board;
        let (project2, board2) = (project.clone(), board.clone());
        match on_store(&self.store, move |store| async move {
            store.get_board(&project2, &board2).await?.ok_or_else(|| {
                not_found(format!(
                    "board `{board2}` not found in project `{project2}`"
                ))
            })
        })
        .await
        {
            Ok(board) => json_result(&board),
            Err(error) => error,
        }
    }

    #[tool(
        description = "List a board's placements with their positions and optional viewport/mode/state overrides. Frame references are short ids (the form get_frame takes)."
    )]
    async fn list_placements(
        &self,
        Parameters(request): Parameters<BoardRequest>,
    ) -> CallToolResult {
        let project = request.project;
        let board = request.board;
        let (project2, board2) = (project.clone(), board.clone());
        match on_store(&self.store, move |store| async move {
            let document = store.get_board(&project2, &board2).await?.ok_or_else(|| {
                not_found(format!(
                    "board `{board2}` not found in project `{project2}`"
                ))
            })?;
            Ok(document
                .frames
                .iter()
                .map(placement_json)
                .collect::<Vec<_>>())
        })
        .await
        {
            Ok(placements) => json_result(&json!({
                "project": project,
                "board": board,
                "placements": placements,
            })),
            Err(error) => error,
        }
    }

    #[tool(
        description = "Create or move a placement: relate a frame to a board at a position, with optional viewport/mode/state overrides. Upserts by (board, placement id), so relating an existing placement id moves it. project, board and frame are short ids. In a running canvas this write raises a live event and repaints the board."
    )]
    async fn relate_place(
        &self,
        Parameters(request): Parameters<RelatePlaceRequest>,
    ) -> CallToolResult {
        let project = request.project;
        let board = request.board;
        let frame = request.frame;
        let placement = request.placement;
        let placement_id = placement.id.clone();
        let (project2, board2, frame2) = (project.clone(), board.clone(), frame.clone());
        match on_store(&self.store, move |store| async move {
            let index = store.record_index(&project2).await?;
            let board_rid = board_rid(&index, &project2, &board2)?.clone();
            let frame_rid = frame_rid(&index, &project2, &frame2)?.clone();
            let placement = Placement {
                id: placement.id,
                // The edge endpoint comes from the resolved frame record id;
                // the IR `frame` field is not part of the edge data
                // (src/storage/mapping.rs documents this), so the flatten
                // file-name form is stored here only for coherence.
                frame: mapping::frame_file_name(&frame2),
                position: placement.position,
                viewport: placement.viewport,
                mode: placement.mode,
                state: placement.state,
            };
            store.relate_place(&board_rid, &frame_rid, &placement).await
        })
        .await
        {
            Ok(edge) => json_result(&json!({
                "related": {
                    "project": project,
                    "board": board,
                    "frame": frame,
                    "placement": placement_id,
                    "edge_id": edge.to_sql(),
                }
            })),
            Err(error) => error,
        }
    }

    #[tool(
        description = "Remove a placement from a board by placement short id. project and board are short ids; a placement id that does not exist on the board is a tool error (not a silent no-op)."
    )]
    async fn unrelate_place(
        &self,
        Parameters(request): Parameters<UnrelatePlaceRequest>,
    ) -> CallToolResult {
        let project = request.project;
        let board = request.board;
        let placement = request.placement;
        let (project2, board2, placement2) = (project.clone(), board.clone(), placement.clone());
        match on_store(&self.store, move |store| async move {
            let index = store.record_index(&project2).await?;
            let board_rid = board_rid(&index, &project2, &board2)?.clone();
            // The delete itself is a no-op on a missing name, which would
            // hide agent typos — check existence first for a clear error.
            let edges = store.list_places(&board_rid).await?;
            let exists = edges
                .iter()
                .any(|edge| edge.get("name").and_then(Json::as_str) == Some(placement2.as_str()));
            if !exists {
                return Err(not_found(format!(
                    "placement `{placement2}` not found on board `{board2}` in project `{project2}`"
                )));
            }
            store.unrelate_place(&board_rid, &placement2).await
        })
        .await
        {
            Ok(()) => json_result(&json!({
                "unrelated": {
                    "project": project,
                    "board": board,
                    "placement": placement,
                }
            })),
            Err(error) => error,
        }
    }

    #[tool(
        description = "List a project's themes as (name, mode) pairs, sorted by name then mode. A frame's theme reference and a placement's mode override select from these."
    )]
    async fn list_themes(&self, Parameters(request): Parameters<ProjectRequest>) -> CallToolResult {
        let project = request.project;
        let project2 = project.clone();
        match on_store(&self.store, move |store| async move {
            // record_index fails with a clear Data error when the project
            // does not exist; its theme rows are unordered, so sort.
            let index = store.record_index(&project2).await?;
            let mut themes: Vec<(String, String)> = index
                .themes
                .iter()
                .map(|(_, name, mode)| (name.clone(), mode.clone()))
                .collect();
            themes.sort();
            Ok(themes)
        })
        .await
        {
            Ok(themes) => json_result(&json!({
                "project": project,
                "themes": themes
                    .iter()
                    .map(|(name, mode)| json!({ "name": name, "mode": mode }))
                    .collect::<Vec<_>>(),
            })),
            Err(error) => error,
        }
    }
}

#[tool_handler(router = self.tool_router.clone())]
impl ServerHandler for ProtoMcp {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("proto", env!("CARGO_PKG_VERSION")))
            .with_instructions(
                "Proto IR workspace tools over the app's embedded store. \
                 create_project creates an empty project from a title; its derived short id \
                 is returned. Identify projects, boards, frames and placements by their short ids \
                 (list_projects, list_boards, list_placements, list_themes return them). \
                 get_frame/get_board return IR document content; save_frame takes the same \
                 shape. Writes raise live events that repaint a running canvas.",
            )
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use std::net::SocketAddr;
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;

    use super::*;
    use crate::loader::load_project;
    use crate::mcp::{MCP_PATH, McpServer, McpServerConfig};
    use crate::storage::live::{ChangeAction, LiveHub};
    use crate::validate::validate_workspace;
    use crate::values::Position;

    /// Positive assertions wait this long for a live event; delivery crosses
    /// several tasks (HTTP -> store runtime -> engine -> pump -> consumer).
    const WAIT: Duration = Duration::from_secs(10);
    /// The HTTP reads are bounded so a protocol hang fails the test instead
    /// of hanging the suite.
    const READ_TIMEOUT: Duration = Duration::from_secs(10);

    // -- Fixtures -----------------------------------------------------------

    fn example_dir(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("examples")
            .join(name)
    }

    /// A temp-dir store with the hello_tabs fixture ingested, shared through
    /// an `Arc` exactly like the canvas shares it.
    async fn fixture_store() -> (tempfile::TempDir, Arc<Store>) {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(Store::open(dir.path()).await.expect("open store"));
        let ws = load_project(&example_dir("hello_tabs_proto")).expect("load fixture");
        let store2 = store.clone();
        store2.ingest_workspace(&ws).await.expect("ingest fixture");
        (dir, store)
    }

    /// Drop the handler and close the store deterministically when the test
    /// holds the last reference.
    async fn teardown(handler: ProtoMcp, store: Arc<Store>) {
        drop(handler);
        if let Ok(store) = Arc::try_unwrap(store) {
            store.close().await.expect("close store");
        }
    }

    /// The text of a tool result's first content block.
    fn result_text(result: &CallToolResult) -> &str {
        match result.content.first() {
            Some(ContentBlock::Text(text)) => &text.text,
            other => panic!("expected text content, got {other:?}"),
        }
    }

    /// The tool result's content parsed as JSON.
    fn result_json(result: &CallToolResult) -> Json {
        serde_json::from_str(result_text(result)).expect("tool result text is JSON")
    }

    fn assert_tool_error(result: &CallToolResult, expect: &str) {
        assert_eq!(
            result.is_error,
            Some(true),
            "expected a tool error containing {expect:?}, got {:?}",
            result_text(result)
        );
        assert!(
            result_text(result).contains(expect),
            "expected the error to contain {expect:?}, got {:?}",
            result_text(result)
        );
    }

    // -- Tool semantics (direct handler calls, no HTTP) ----------------------

    #[tokio::test(flavor = "multi_thread")]
    async fn list_projects_returns_the_ingested_project() {
        let (_dir, store) = fixture_store().await;
        let handler = ProtoMcp::new(store.clone());

        let result = handler.list_projects().await;
        assert_eq!(result.is_error, Some(false));
        let json = result_json(&result);
        let projects = json["projects"].as_array().expect("projects array");
        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0]["name"], "hello-tabs");
        assert_eq!(projects[0]["title"], "Hello Tabs");

        teardown(handler, store).await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn create_project_builds_an_empty_valid_project_through_the_shared_path() {
        let (_dir, store) = fixture_store().await;
        let handler = ProtoMcp::new(store.clone());

        let result = handler
            .create_project(Parameters(CreateProjectRequest {
                title: "  Agent Project  ".into(),
            }))
            .await;
        assert_eq!(result.is_error, Some(false), "{}", result_text(&result));
        let created = result_json(&result);
        assert_eq!(created["created"]["name"], "agent-project");
        assert_eq!(created["created"]["title"], "Agent Project");
        assert!(
            created["created"]["record_id"]
                .as_str()
                .is_some_and(|id| id.starts_with("project:")),
            "the confirmation carries the record id: {created}"
        );

        // The tool landed through the one shared store path, and the result
        // is an empty workspace that validates without findings.
        let workspace = store
            .load_workspace("agent-project")
            .await
            .expect("load created project");
        assert!(
            validate_workspace(&workspace).is_empty(),
            "the MCP-created project validates cleanly"
        );
        assert_eq!(workspace.boards.len(), 1);
        assert_eq!(workspace.boards[0].1.meta.id, "main");
        assert_eq!(workspace.boards[0].1.meta.title.as_deref(), Some("Main"));
        assert!(workspace.boards[0].1.frames.is_empty());
        assert!(workspace.frames.is_empty());
        assert!(workspace.themes.is_empty());

        let boards = handler
            .list_boards(Parameters(ProjectRequest {
                project: "agent-project".into(),
            }))
            .await;
        assert_eq!(result_json(&boards)["boards"], json!(["main"]));

        // Creation is not an upsert, and an unusable title is a clear tool
        // error rather than a panic or a silently empty short id.
        let duplicate = handler
            .create_project(Parameters(CreateProjectRequest {
                title: "agent project".into(),
            }))
            .await;
        assert_tool_error(&duplicate, "project `agent-project` already exists");
        let invalid = handler
            .create_project(Parameters(CreateProjectRequest {
                title: "!!!".into(),
            }))
            .await;
        assert_tool_error(&invalid, "at least one ASCII letter or digit");

        teardown(handler, store).await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn get_frame_returns_the_ir_content_and_unknown_frames_are_tool_errors() {
        let (_dir, store) = fixture_store().await;
        let handler = ProtoMcp::new(store.clone());

        let result = handler
            .get_frame(Parameters(GetFrameRequest {
                project: "hello-tabs".into(),
                frame: "hello".into(),
            }))
            .await;
        assert_eq!(result.is_error, Some(false));
        let json = result_json(&result);
        assert_eq!(json["id"], "hello");
        assert_eq!(json["theme"]["name"], "brand");
        assert!(
            json["root"].is_object(),
            "the frame content carries the root node"
        );

        // Unknown frame and unknown project are tool errors, not panics.
        let missing = handler
            .get_frame(Parameters(GetFrameRequest {
                project: "hello-tabs".into(),
                frame: "nope".into(),
            }))
            .await;
        assert_tool_error(&missing, "frame `nope` not found in project `hello-tabs`");
        let no_project = handler
            .get_frame(Parameters(GetFrameRequest {
                project: "nope".into(),
                frame: "hello".into(),
            }))
            .await;
        assert_tool_error(&no_project, "not found");

        teardown(handler, store).await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn save_frame_round_trips_through_the_crud_layer() {
        let (_dir, store) = fixture_store().await;
        let handler = ProtoMcp::new(store.clone());

        // Read-modify-write through the tools, the agent flow.
        let get = handler
            .get_frame(Parameters(GetFrameRequest {
                project: "hello-tabs".into(),
                frame: "hello".into(),
            }))
            .await;
        let mut frame = result_json(&get);
        frame["title"] = json!("Hello from MCP");

        let save = handler
            .save_frame(Parameters(SaveFrameRequest {
                project: "hello-tabs".into(),
                frame: serde_json::from_value(frame).expect("frame JSON deserializes"),
            }))
            .await;
        assert_eq!(save.is_error, Some(false), "{}", result_text(&save));
        let saved = result_json(&save);
        assert_eq!(saved["saved"]["project"], "hello-tabs");
        assert_eq!(saved["saved"]["frame"], "hello");
        assert!(
            saved["saved"]["record_id"]
                .as_str()
                .is_some_and(|id| id.starts_with("frame:")),
            "the confirmation carries the record id: {saved}"
        );

        // The write landed through the shared store's CRUD layer.
        let stored = store
            .get_frame("hello-tabs", "hello")
            .await
            .expect("re-read")
            .expect("frame exists");
        assert_eq!(stored.title.as_deref(), Some("Hello from MCP"));

        // A save into an unknown project is a tool error.
        let bad = handler
            .save_frame(Parameters(SaveFrameRequest {
                project: "nope".into(),
                frame: stored,
            }))
            .await;
        assert_tool_error(&bad, "project `nope` not found");

        teardown(handler, store).await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn list_boards_preserves_menu_order() {
        let (_dir, store) = fixture_store().await;
        let handler = ProtoMcp::new(store.clone());

        let result = handler
            .list_boards(Parameters(ProjectRequest {
                project: "hello-tabs".into(),
            }))
            .await;
        assert_eq!(result.is_error, Some(false));
        let json = result_json(&result);
        assert_eq!(
            json["boards"],
            json!(["hello", "list"]),
            "menu order, short ids (the fixture lists hello.board.json first)"
        );

        let missing = handler
            .list_boards(Parameters(ProjectRequest {
                project: "nope".into(),
            }))
            .await;
        assert_tool_error(&missing, "project `nope` not found");

        teardown(handler, store).await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn get_board_includes_placements() {
        let (_dir, store) = fixture_store().await;
        let handler = ProtoMcp::new(store.clone());

        let result = handler
            .get_board(Parameters(BoardRequest {
                project: "hello-tabs".into(),
                board: "hello".into(),
            }))
            .await;
        assert_eq!(result.is_error, Some(false));
        let json = result_json(&result);
        assert_eq!(json["meta"]["id"], "hello");
        let placements = json["frames"].as_array().expect("placements");
        assert_eq!(
            placements.len(),
            2,
            "the fixture places the hello frame twice"
        );
        assert_eq!(placements[0]["frame"], "hello.frame.json");

        teardown(handler, store).await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn list_placements_carries_positions_and_short_frame_names() {
        let (_dir, store) = fixture_store().await;
        let handler = ProtoMcp::new(store.clone());

        let result = handler
            .list_placements(Parameters(BoardRequest {
                project: "hello-tabs".into(),
                board: "hello".into(),
            }))
            .await;
        assert_eq!(result.is_error, Some(false));
        let json = result_json(&result);
        let placements = json["placements"].as_array().expect("placements");
        assert_eq!(placements.len(), 2);
        let watch = placements
            .iter()
            .find(|p| p["id"] == "hello-watch")
            .expect("hello-watch placement");
        assert_eq!(watch["frame"], "hello", "short frame id, not the file name");
        assert_eq!(watch["position"], json!({ "x": 450, "y": 0 }));
        assert_eq!(watch["viewport"], json!({ "width": 396, "height": 484 }));

        teardown(handler, store).await;
    }

    /// Call the relate_place tool with a minimal placement on the hello
    /// board (a helper fn, not a closure: the tool method's future borrows
    /// the handler, which a closure returning a future cannot express).
    async fn relate_tool(handler: &ProtoMcp, id: &str, x: i64, y: i64) -> CallToolResult {
        handler
            .relate_place(Parameters(RelatePlaceRequest {
                project: "hello-tabs".into(),
                board: "hello".into(),
                frame: "list".into(),
                placement: PlacementInput {
                    id: id.to_string(),
                    position: Position { x, y },
                    viewport: None,
                    mode: Some("light".to_string()),
                    state: None,
                },
            }))
            .await
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn relate_place_creates_and_moves_a_placement() {
        let (_dir, store) = fixture_store().await;
        let handler = ProtoMcp::new(store.clone());

        let created = relate_tool(&handler, "mcp-placement", 10, 20).await;
        assert_eq!(created.is_error, Some(false), "{}", result_text(&created));
        assert_eq!(
            result_json(&created)["related"]["placement"],
            "mcp-placement"
        );

        // The edge landed: the board read shows the new placement.
        let board = store
            .get_board("hello-tabs", "hello")
            .await
            .expect("read board")
            .expect("board exists");
        let placement = board
            .frames
            .iter()
            .find(|p| p.id == "mcp-placement")
            .expect("placement exists");
        assert_eq!(placement.position, Position { x: 10, y: 20 });
        assert_eq!(placement.frame, "list.frame.json");
        assert_eq!(placement.mode.as_deref(), Some("light"));

        // Re-relating the same id moves it (upsert), not duplicates.
        let moved = relate_tool(&handler, "mcp-placement", 99, 88).await;
        assert_eq!(moved.is_error, Some(false), "{}", result_text(&moved));
        let board = store
            .get_board("hello-tabs", "hello")
            .await
            .expect("read board")
            .expect("board exists");
        let matching: Vec<_> = board
            .frames
            .iter()
            .filter(|p| p.id == "mcp-placement")
            .collect();
        assert_eq!(matching.len(), 1, "upsert, not duplicate");
        assert_eq!(matching[0].position, Position { x: 99, y: 88 });

        // Unknown board/frame are tool errors.
        let bad_board = handler
            .relate_place(Parameters(RelatePlaceRequest {
                project: "hello-tabs".into(),
                board: "nope".into(),
                frame: "list".into(),
                placement: PlacementInput {
                    id: "p".into(),
                    position: Position { x: 0, y: 0 },
                    viewport: None,
                    mode: None,
                    state: None,
                },
            }))
            .await;
        assert_tool_error(&bad_board, "board `nope` not found");
        let bad_frame = handler
            .relate_place(Parameters(RelatePlaceRequest {
                project: "hello-tabs".into(),
                board: "hello".into(),
                frame: "nope".into(),
                placement: PlacementInput {
                    id: "p".into(),
                    position: Position { x: 0, y: 0 },
                    viewport: None,
                    mode: None,
                    state: None,
                },
            }))
            .await;
        assert_tool_error(&bad_frame, "frame `nope` not found");

        teardown(handler, store).await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn unrelate_place_removes_and_rejects_unknown_placements() {
        let (_dir, store) = fixture_store().await;
        let handler = ProtoMcp::new(store.clone());

        let removed = handler
            .unrelate_place(Parameters(UnrelatePlaceRequest {
                project: "hello-tabs".into(),
                board: "hello".into(),
                placement: "hello-watch".into(),
            }))
            .await;
        assert_eq!(removed.is_error, Some(false), "{}", result_text(&removed));
        let board = store
            .get_board("hello-tabs", "hello")
            .await
            .expect("read board")
            .expect("board exists");
        assert_eq!(board.frames.len(), 1, "the hello-watch placement is gone");
        assert_eq!(board.frames[0].id, "hello-mobile");

        // A placement id that does not exist is a clear tool error, not a
        // silent no-op.
        let missing = handler
            .unrelate_place(Parameters(UnrelatePlaceRequest {
                project: "hello-tabs".into(),
                board: "hello".into(),
                placement: "hello-watch".into(),
            }))
            .await;
        assert_tool_error(
            &missing,
            "placement `hello-watch` not found on board `hello`",
        );

        teardown(handler, store).await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn list_themes_returns_name_mode_pairs() {
        let (_dir, store) = fixture_store().await;
        let handler = ProtoMcp::new(store.clone());

        let result = handler
            .list_themes(Parameters(ProjectRequest {
                project: "hello-tabs".into(),
            }))
            .await;
        assert_eq!(result.is_error, Some(false));
        let json = result_json(&result);
        assert_eq!(
            json["themes"],
            json!([{ "name": "brand", "mode": "light" }])
        );

        let missing = handler
            .list_themes(Parameters(ProjectRequest {
                project: "nope".into(),
            }))
            .await;
        assert_tool_error(&missing, "project `nope` not found");

        teardown(handler, store).await;
    }

    #[test]
    fn file_name_suffix_stripping_inverts_the_flatten_mapping() {
        assert_eq!(board_name_from_file_name("hello.board.json"), "hello");
        assert_eq!(frame_name_from_file_name("hello.frame.json"), "hello");
        // The inverse holds for names that themselves contain the suffix:
        // stripping removes only the last occurrence.
        assert_eq!(
            board_name_from_file_name("a.board.json.board.json"),
            "a.board.json"
        );
        // Non-matching names pass through untouched.
        assert_eq!(board_name_from_file_name("hello"), "hello");
        // And the round-trip through the mapping functions is exact.
        assert_eq!(
            board_name_from_file_name(&mapping::board_file_name("hello")),
            "hello"
        );
        assert_eq!(
            frame_name_from_file_name(&mapping::frame_file_name("hello")),
            "hello"
        );
    }

    // -- A minimal hand-rolled streamable-HTTP MCP client --------------------
    //
    // Raw JSON-RPC over raw HTTP/1.1 on a tokio TcpStream, so the protocol
    // tests check the server independently of any SDK client code. Supports
    // exactly what the tests need: POST with a JSON body, response framing
    // by Content-Length or chunked transfer-encoding, and SSE event streams
    // (the first data-bearing event carries the JSON-RPC payload).

    struct RawResponse {
        status: u16,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    }

    impl RawResponse {
        fn header(&self, name: &str) -> Option<&str> {
            self.headers
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case(name))
                .map(|(_, value)| value.as_str())
        }

        /// The JSON-RPC payload of the response: the JSON body directly, or
        /// the first data-bearing SSE event.
        fn json_payload(&self) -> Json {
            let content_type = self.header("content-type").unwrap_or("");
            if content_type.starts_with("text/event-stream") {
                let text = String::from_utf8_lossy(&self.body).replace("\r\n", "\n");
                for event in text.split("\n\n") {
                    let data: Vec<&str> = event
                        .lines()
                        .filter_map(|line| line.strip_prefix("data:"))
                        .map(str::trim)
                        .collect();
                    if data.is_empty() {
                        continue;
                    }
                    let joined = data.join("\n");
                    if joined.is_empty() {
                        continue;
                    }
                    return serde_json::from_str(&joined).expect("SSE data is JSON");
                }
                panic!("no data-bearing SSE event in {text:?}");
            }
            serde_json::from_slice(&self.body).expect("JSON response body")
        }
    }

    struct TestClient {
        addr: SocketAddr,
        session_id: Option<String>,
        protocol_version: Option<String>,
        next_id: u64,
    }

    impl TestClient {
        fn connect(addr: SocketAddr) -> Self {
            Self {
                addr,
                session_id: None,
                protocol_version: None,
                next_id: 0,
            }
        }

        fn next_id(&mut self) -> u64 {
            self.next_id += 1;
            self.next_id
        }

        /// One POST; `session` adds the session and protocol-version headers
        /// the post-handshake requests carry.
        async fn post(&mut self, payload: &Json, session: bool) -> RawResponse {
            let body = serde_json::to_string(payload).expect("serialize request");
            let mut stream = TcpStream::connect(self.addr).await.expect("connect");
            let mut head = format!(
                "POST {MCP_PATH} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nAccept: application/json, text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n",
                self.addr,
                body.len()
            );
            if session {
                if let Some(session_id) = &self.session_id {
                    head.push_str(&format!("Mcp-Session-Id: {session_id}\r\n"));
                }
                if let Some(version) = &self.protocol_version {
                    head.push_str(&format!("MCP-Protocol-Version: {version}\r\n"));
                }
            }
            head.push_str("\r\n");
            stream.write_all(head.as_bytes()).await.expect("write head");
            stream.write_all(body.as_bytes()).await.expect("write body");
            read_response(&mut stream).await
        }

        /// The initialize handshake plus the `notifications/initialized`
        /// notification that completes it; captures the session id and the
        /// negotiated protocol version. Returns the initialize result payload.
        async fn initialize(&mut self) -> Json {
            let id = self.next_id();
            let response = self
                .post(
                    &json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "method": "initialize",
                        "params": {
                            "protocolVersion": "2025-11-25",
                            "capabilities": {},
                            "clientInfo": { "name": "proto-mcp-test", "version": "0" }
                        }
                    }),
                    false,
                )
                .await;
            assert_eq!(response.status, 200, "initialize status: {response:?}");
            self.session_id = response.header("mcp-session-id").map(str::to_owned);
            let payload = response.json_payload();
            self.protocol_version = payload["result"]["protocolVersion"]
                .as_str()
                .map(str::to_owned);
            let initialized = self
                .post(
                    &json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
                    true,
                )
                .await;
            assert_eq!(
                initialized.status, 202,
                "notifications/initialized is accepted: {initialized:?}"
            );
            payload
        }

        /// One JSON-RPC request after the handshake; returns the payload.
        async fn call(&mut self, method: &str, params: Json) -> Json {
            let id = self.next_id();
            let response = self
                .post(
                    &json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }),
                    true,
                )
                .await;
            assert_eq!(response.status, 200, "{method} status: {response:?}");
            let payload = response.json_payload();
            assert_eq!(payload["id"], json!(id), "{method} response id");
            payload
        }

        async fn call_tool(&mut self, name: &str, arguments: Json) -> Json {
            self.call(
                "tools/call",
                json!({ "name": name, "arguments": arguments }),
            )
            .await
        }
    }

    impl std::fmt::Debug for RawResponse {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("RawResponse")
                .field("status", &self.status)
                .field("headers", &self.headers)
                .field("body", &String::from_utf8_lossy(&self.body))
                .finish()
        }
    }

    /// Find a subslice, returning its start index.
    fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
        haystack
            .windows(needle.len())
            .position(|window| window == needle)
    }

    /// Decode a chunked transfer-encoded body.
    fn decode_chunked(raw: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut rest = raw;
        loop {
            let line_end = find_subslice(rest, b"\r\n").expect("chunk size line");
            let size_str = String::from_utf8_lossy(&rest[..line_end]).to_string();
            let size = usize::from_str_radix(size_str.split(';').next().unwrap_or("").trim(), 16)
                .expect("chunk size is hex");
            rest = &rest[line_end + 2..];
            if size == 0 {
                break;
            }
            out.extend_from_slice(&rest[..size]);
            rest = &rest[size + 2..]; // data + CRLF
        }
        out
    }

    /// Read one full HTTP/1.1 response. The tests send `Connection: close`,
    /// so the body always ends at EOF (rmcp closes a POST's SSE stream once
    /// the JSON-RPC response is delivered — its session layer closes the
    /// request-wise channel).
    async fn read_response(stream: &mut TcpStream) -> RawResponse {
        let raw = tokio::time::timeout(READ_TIMEOUT, async {
            let mut buf = Vec::new();
            let mut chunk = [0u8; 8192];
            loop {
                let n = stream.read(&mut chunk).await.expect("read response");
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
            }
            buf
        })
        .await
        .expect("response read timed out");

        let head_end = find_subslice(&raw, b"\r\n\r\n").expect("response head terminator");
        let head = String::from_utf8_lossy(&raw[..head_end]).to_string();
        let mut lines = head.split("\r\n");
        let status = lines
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|code| code.parse::<u16>().ok())
            .expect("status code");
        let headers: Vec<(String, String)> = lines
            .filter_map(|line| {
                line.split_once(':')
                    .map(|(key, value)| (key.trim().to_string(), value.trim().to_string()))
            })
            .collect();
        let body_raw = &raw[head_end + 4..];
        let chunked = headers.iter().any(|(key, value)| {
            key.eq_ignore_ascii_case("transfer-encoding") && value.eq_ignore_ascii_case("chunked")
        });
        let body = if chunked {
            decode_chunked(body_raw)
        } else {
            body_raw.to_vec()
        };
        RawResponse {
            status,
            headers,
            body,
        }
    }

    /// A running server on an ephemeral port over the fixture store, plus a
    /// client that completed the handshake.
    async fn running_server() -> (tempfile::TempDir, Arc<Store>, McpServer, TestClient) {
        let (dir, store) = fixture_store().await;
        let server =
            McpServer::start(store.clone(), McpServerConfig { port: 0 }).expect("start MCP server");
        assert!(server.local_addr().ip().is_loopback(), "loopback only");
        assert_ne!(server.local_addr().port(), 0, "ephemeral port resolved");
        let mut client = TestClient::connect(server.local_addr());
        client.initialize().await;
        (dir, store, server, client)
    }

    // -- Protocol level (real HTTP) ------------------------------------------

    #[tokio::test(flavor = "multi_thread")]
    async fn initialize_handshake_opens_a_session_and_advertises_tools() {
        let (dir, store) = fixture_store().await;
        let server =
            McpServer::start(store.clone(), McpServerConfig { port: 0 }).expect("start MCP server");
        let mut client = TestClient::connect(server.local_addr());

        let payload = client.initialize().await;
        assert_eq!(payload["result"]["serverInfo"]["name"], "proto");
        assert!(
            payload["result"]["capabilities"]["tools"].is_object(),
            "the tools capability is advertised: {payload}"
        );
        assert!(
            client.session_id.is_some(),
            "the stateful default issues an Mcp-Session-Id"
        );
        assert!(client.protocol_version.is_some(), "a version is negotiated");

        server.stop().await;
        drop(client);
        if let Ok(store) = Arc::try_unwrap(store) {
            store.close().await.expect("close store");
        }
        drop(dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn tools_list_returns_the_exact_tool_set_with_valid_input_schemas() {
        let (_dir, store, server, mut client) = running_server().await;

        let listed = client.call("tools/list", json!({})).await;
        let tools = listed["result"]["tools"].as_array().expect("tools array");
        let mut names: Vec<&str> = tools
            .iter()
            .map(|tool| tool["name"].as_str().expect("tool name"))
            .collect();
        names.sort_unstable();
        assert_eq!(
            names,
            vec![
                "create_project",
                "get_board",
                "get_frame",
                "list_boards",
                "list_placements",
                "list_projects",
                "list_themes",
                "relate_place",
                "save_frame",
                "unrelate_place",
            ],
            "the exact tool set"
        );

        for tool in tools {
            let name = tool["name"].as_str().unwrap_or("?");
            let schema = &tool["inputSchema"];
            assert_eq!(
                schema["type"],
                json!("object"),
                "{name} input schema is an object schema"
            );
            assert!(
                tool["description"].as_str().is_some_and(|d| !d.is_empty()),
                "{name} carries a description"
            );
            // The schema compiles as a real JSON Schema (draft 2020-12).
            jsonschema::validator_for(schema)
                .unwrap_or_else(|e| panic!("{name} input schema is invalid: {e}"));
        }

        // Spot-check the shapes the agent relies on, and that the schemas
        // actually validate arguments.
        let by_name = |name: &str| {
            listed["result"]["tools"]
                .as_array()
                .expect("tools")
                .iter()
                .find(|tool| tool["name"] == name)
                .unwrap_or_else(|| panic!("tool {name}"))
                .clone()
        };
        let create_project = by_name("create_project");
        assert_eq!(create_project["inputSchema"]["required"], json!(["title"]));
        let get_frame = by_name("get_frame");
        assert_eq!(
            get_frame["inputSchema"]["required"],
            json!(["project", "frame"])
        );
        let validator =
            jsonschema::validator_for(&get_frame["inputSchema"]).expect("get_frame schema");
        assert!(
            validator
                .validate(&json!({ "project": "hello-tabs", "frame": "hello" }))
                .is_ok(),
            "well-formed arguments validate"
        );
        assert!(
            validator.validate(&json!({ "project": 42 })).is_err(),
            "malformed arguments are rejected by the schema"
        );
        let relate = by_name("relate_place");
        assert_eq!(
            relate["inputSchema"]["required"],
            json!(["project", "board", "frame", "placement"])
        );
        let save = by_name("save_frame");
        assert_eq!(save["inputSchema"]["required"], json!(["project", "frame"]));
        assert!(
            save["inputSchema"]["properties"]["frame"].is_object(),
            "save_frame advertises the frame document schema"
        );

        server.stop().await;
        drop(client);
        if let Ok(store) = Arc::try_unwrap(store) {
            store.close().await.expect("close store");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_read_tool_call_returns_correct_content_over_http() {
        let (_dir, store, server, mut client) = running_server().await;

        let response = client.call_tool("list_projects", json!({})).await;
        assert_eq!(
            response["result"]["isError"],
            json!(false),
            "a read succeeds: {response}"
        );
        let text = response["result"]["content"][0]["text"]
            .as_str()
            .expect("text content");
        let parsed: Json = serde_json::from_str(text).expect("content is JSON");
        assert_eq!(parsed["projects"][0]["name"], "hello-tabs");
        assert_eq!(parsed["projects"][0]["title"], "Hello Tabs");

        let frame = client
            .call_tool(
                "get_frame",
                json!({ "project": "hello-tabs", "frame": "hello" }),
            )
            .await;
        assert_eq!(frame["result"]["isError"], json!(false));
        let text = frame["result"]["content"][0]["text"]
            .as_str()
            .expect("text content");
        let parsed: Json = serde_json::from_str(text).expect("content is JSON");
        assert_eq!(parsed["id"], "hello");

        server.stop().await;
        drop(client);
        if let Ok(store) = Arc::try_unwrap(store) {
            store.close().await.expect("close store");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_unknown_tool_is_a_proper_mcp_error() {
        let (_dir, store, server, mut client) = running_server().await;

        let response = client.call_tool("no_such_tool", json!({})).await;
        assert_eq!(
            response["error"]["code"],
            json!(-32602),
            "unknown tool -> JSON-RPC invalid params: {response}"
        );
        assert!(
            response["error"]["message"]
                .as_str()
                .unwrap_or("")
                .contains("tool not found"),
            "the error message is clear: {response}"
        );

        server.stop().await;
        drop(client);
        if let Ok(store) = Arc::try_unwrap(store) {
            store.close().await.expect("close store");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn malformed_arguments_are_tool_errors_with_a_clear_message() {
        let (_dir, store, server, mut client) = running_server().await;

        // Wrong type and a missing required field: rmcp's router converts
        // argument-deserialization failures into a tool error result so the
        // caller sees the message (rmcp src/handler/server/router/tool.rs,
        // into_tool_argument_error).
        let response = client
            .call_tool("get_frame", json!({ "project": 42 }))
            .await;
        assert_eq!(
            response["result"]["isError"],
            json!(true),
            "malformed arguments are a tool error: {response}"
        );
        let message = response["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or("");
        assert!(
            message.contains("failed to deserialize parameters"),
            "the deserialization message reaches the caller: {response}"
        );
        assert!(
            message.contains("expected a string"),
            "the message names the actual problem: {response}"
        );

        // A domain failure inside a valid call is a tool error (isError),
        // not a protocol error.
        let missing = client
            .call_tool(
                "get_frame",
                json!({ "project": "hello-tabs", "frame": "nope" }),
            )
            .await;
        assert_eq!(missing["result"]["isError"], json!(true), "{missing}");
        assert!(
            missing["result"]["content"][0]["text"]
                .as_str()
                .unwrap_or("")
                .contains("frame `nope` not found"),
            "the tool error message is clear: {missing}"
        );

        server.stop().await;
        drop(client);
        if let Ok(store) = Arc::try_unwrap(store) {
            store.close().await.expect("close store");
        }
    }

    // -- End-to-end: agent write -> DB state + live event --------------------
    //
    // These prove the agent-write -> live-event -> canvas-repaint chain up
    // to the canvas boundary (the boundary itself is proven by the driver
    // test a_crud_write_repaints_only_the_affected_state): the write goes
    // through real HTTP MCP into the SHARED store, the DB state changes
    // (re-read through the CRUD layer), and a LiveHub subscriber on the same
    // store receives the corresponding Change event.

    #[tokio::test(flavor = "multi_thread")]
    async fn an_mcp_save_frame_write_changes_the_db_and_raises_the_live_event() {
        let (_dir, store) = fixture_store().await;
        // The same observation point the canvas bridge uses, on the shared
        // store, subscribed BEFORE the write (a receiver only sees events
        // published after its creation).
        let hub = LiveHub::new(&store);
        let mut rx = hub.subscribe("frame").await.expect("subscribe frame");

        let server =
            McpServer::start(store.clone(), McpServerConfig { port: 0 }).expect("start MCP server");
        let mut client = TestClient::connect(server.local_addr());
        client.initialize().await;

        // The agent flow over real HTTP MCP: read, modify, write back.
        let get = client
            .call_tool(
                "get_frame",
                json!({ "project": "hello-tabs", "frame": "hello" }),
            )
            .await;
        let mut frame: Json =
            serde_json::from_str(get["result"]["content"][0]["text"].as_str().expect("text"))
                .expect("frame JSON");
        frame["title"] = json!("Hello from MCP");
        let save = client
            .call_tool(
                "save_frame",
                json!({ "project": "hello-tabs", "frame": frame }),
            )
            .await;
        assert_eq!(
            save["result"]["isError"],
            json!(false),
            "the MCP write succeeds: {save}"
        );

        // (a) The DB state changed, re-read through the CRUD layer on the
        // shared store.
        let stored = store
            .get_frame("hello-tabs", "hello")
            .await
            .expect("re-read through crud")
            .expect("frame exists");
        assert_eq!(stored.title.as_deref(), Some("Hello from MCP"));

        // (b) The LiveHub subscriber received the corresponding Change
        // event — the agent-write -> live-event link.
        let change = tokio::time::timeout(WAIT, rx.recv())
            .await
            .expect("timed out waiting for the live event")
            .expect("the live channel is open");
        assert_eq!(change.table, "frame");
        assert_eq!(change.action, ChangeAction::Update);
        let index = store
            .record_index("hello-tabs")
            .await
            .expect("record index");
        let hello_rid = index
            .frames
            .iter()
            .find(|(_, name)| name == "hello")
            .map(|(rid, _)| rid.to_sql());
        assert_eq!(
            Some(change.record_id.as_str()),
            hello_rid.as_deref(),
            "the event carries the saved frame's record id"
        );

        server.stop().await;
        hub.close().await.expect("close hub");
        drop(client);
        if let Ok(store) = Arc::try_unwrap(store) {
            store.close().await.expect("close store");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_mcp_relate_place_write_changes_the_db_and_raises_the_live_event() {
        let (_dir, store) = fixture_store().await;
        let hub = LiveHub::new(&store);
        let mut rx = hub.subscribe("places").await.expect("subscribe places");

        let server =
            McpServer::start(store.clone(), McpServerConfig { port: 0 }).expect("start MCP server");
        let mut client = TestClient::connect(server.local_addr());
        client.initialize().await;

        let relate = client
            .call_tool(
                "relate_place",
                json!({
                    "project": "hello-tabs",
                    "board": "hello",
                    "frame": "list",
                    "placement": {
                        "id": "mcp-placement",
                        "position": { "x": 10, "y": 20 },
                        "mode": "light"
                    }
                }),
            )
            .await;
        assert_eq!(
            relate["result"]["isError"],
            json!(false),
            "the MCP write succeeds: {relate}"
        );

        // (a) The DB state changed, re-read through the CRUD layer.
        let board = store
            .get_board("hello-tabs", "hello")
            .await
            .expect("re-read through crud")
            .expect("board exists");
        let placement = board
            .frames
            .iter()
            .find(|p| p.id == "mcp-placement")
            .expect("the placement exists");
        assert_eq!(placement.position, Position { x: 10, y: 20 });
        assert_eq!(placement.frame, "list.frame.json");
        assert_eq!(placement.mode.as_deref(), Some("light"));

        // (b) The places subscriber received the corresponding Change event.
        let change = tokio::time::timeout(WAIT, rx.recv())
            .await
            .expect("timed out waiting for the live event")
            .expect("the live channel is open");
        assert_eq!(change.table, "places");
        assert_eq!(change.action, ChangeAction::Create);

        server.stop().await;
        hub.close().await.expect("close hub");
        drop(client);
        if let Ok(store) = Arc::try_unwrap(store) {
            store.close().await.expect("close store");
        }
    }

    // -- The server shares the app's store -----------------------------------

    /// The server never opens its own Store. Three angles, one test:
    ///
    /// 1. Structural: [`McpServer::start`] takes the app's `Arc<Store>` —
    ///    there is no path parameter and no `Store::open` call anywhere in
    ///    src/mcp/, so there is nothing to open a second store with.
    /// 2. The engine rejects a second open of the same directory even in
    ///    this process (src/storage/mod.rs pins this) — so a server that
    ///    tried to open its own store on the same directory could not have
    ///    started, and the still-held lock proves the shared store was not
    ///    replaced or released.
    /// 3. Behavioral: the fixture ingested through the shared store is
    ///    served, and the e2e tests above prove writes land in the shared
    ///    store and raise events on its LiveHub — a second connection to a
    ///    different directory could do neither.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_server_shares_the_store_connection() {
        let (dir, store) = fixture_store().await;
        let server =
            McpServer::start(store.clone(), McpServerConfig { port: 0 }).expect("start MCP server");
        let mut client = TestClient::connect(server.local_addr());
        client.initialize().await;

        // Angle 3a: the shared store's data is served.
        let response = client.call_tool("list_projects", json!({})).await;
        let text = response["result"]["content"][0]["text"]
            .as_str()
            .expect("text content");
        let parsed: Json = serde_json::from_str(text).expect("content is JSON");
        assert_eq!(parsed["projects"][0]["name"], "hello-tabs");

        // Angle 2: the directory lock is still held exclusively by the
        // shared store while the server runs.
        match Store::open(dir.path()).await {
            Err(StorageError::LockHeld { .. }) => {}
            Err(other) => panic!("expected LockHeld, got {other:?}"),
            Ok(_) => panic!("a second open of the same directory succeeded"),
        }

        server.stop().await;
        drop(client);
        if let Ok(store) = Arc::try_unwrap(store) {
            store.close().await.expect("close store");
        }
    }
}
