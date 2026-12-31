//! Store ownership and the live-query bridge of the canvas (Phase 3b-2,
//! ChemisTechlabs/proto#5).
//!
//! This module wires the pure live-update brain ([`crate::live_update`]) to
//! GPUI and the embedded store, delivering the maintainer requirement
//! "Data should be observed directly from surrealdb in live queries. After
//! any change, repaint specific canvas component.":
//!
//! - The canvas owns ONE [`Store`], opened lazily on first DB use at
//!   [`default_store_path`]. The store directory resolution is shared with
//!   the CLI (`src/storage/paths.rs`): the `PROTO_CANVAS_DB` environment
//!   variable overrides it, the default is the platform app-data directory,
//!   falling back to `./data/proto-db` — the same relative path
//!   `surrealkit.toml`'s `local` target uses. A `LockHeld` open failure
//!   (another process holds the engine directory) surfaces as an alert
//!   dialog per the existing error pattern.
//! - Projects open from the store through the same pipeline shape as the
//!   filesystem flow: `load_workspace` -> [`super::validate_loaded`]
//!   (validate -> `ThemeSet::new`) -> project state, plus the
//!   record-id index ([`Store::record_index`]) the live bridge needs.
//! - The [`AUTO_OPEN_ENV`](super::AUTO_OPEN_ENV) directory is ingested into
//!   the store ([`Store::ingest_workspace`]) and then opened from the DB.
//! - Phase 4: when the store opens, the in-process MCP server
//!   ([`crate::mcp`]) starts alongside it, sharing this very `Store`
//!   instance — an agent write through MCP travels the same CRUD ->
//!   live-event -> bridge path as any other write. `PROTO_MCP=0` disables
//!   the server; a start failure is non-fatal (stderr carries the reason).
//!
//! ## The tokio -> GPUI bridge
//!
//! GPUI's executor is smol-based, NOT tokio; the store owns a dedicated
//! tokio runtime (`src/storage/mod.rs`). The bridge crosses the two
//! runtimes at exactly two kinds of edges, both runtime-agnostic:
//!
//! 1. **Events in**: [`LiveHub::subscribe`] returns a
//!    `tokio::sync::broadcast::Receiver<Change>`. `Receiver::recv()` is
//!    runtime-agnostic (tokio's sync primitives need no runtime
//!    context), so the bridge loop awaits it directly inside
//!    `cx.spawn_in` on the GPUI foreground executor. The per-table
//!    receivers are merged with `futures::stream::select_all`, so one
//!    task per open project processes its events sequentially.
//! 2. **Store work out**: every DB read (the open flow, the per-event
//!    re-reads, the ownership resolution) is spawned on the store's
//!    runtime via `store.runtime().spawn(..)` and awaited through the
//!    task's `JoinHandle`, which is runtime-agnostic to await (the same
//!    pattern [`Store::open`] documents). The UI executor never blocks
//!    on store calls and no `block_on` exists anywhere.
//!
//! ## Per-event flow
//!
//! 1. Membership: Update/Delete events route by index membership; Create
//!    events carry an unknown record id, so the bridge resolves the
//!    owning project first ([`Store::record_owner`]).
//! 2. [`plan_change`] decides relatedness and the re-reads (pure).
//! 3. [`fetch_rereads`] re-reads the affected records on the store runtime.
//! 4. [`apply_change`] updates the workspace, index and render cache (pure)
//!    and reports the repaint set; the bridge rebuilds the `ThemeSet`
//!    on theme changes, the tabs on chrome changes, bumps the content
//!    revision (tree rebuild) and calls `cx.notify()` only when the
//!    visible content changed.
//!
//! A lagging receiver (`RecvError::Lagged`) triggers a full project reload
//! ([`resync_project`]) — events are change hints, not state. A bridge task
//! stops when its project is closed, re-opened (generation change) or the
//! view is gone.
//!
//! ## Gapless start
//!
//! A broadcast receiver only observes events published after its creation,
//! so a write landing between the project open and the subscriptions would
//! never arrive. The bridge therefore re-reads the whole project once
//! ([`resync_project`]) as soon as every receiver exists — later writes
//! raise events, earlier ones are picked up by that read — and only then
//! marks the project state `live_ready`. No change is silently missed, and
//! readers (the driver test) can order their writes after the bridge is
//! listening.

use std::cell::Cell;
use std::path::PathBuf;
use std::sync::Arc;

use futures::StreamExt as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::label::Label;
use gpui_kit::{
    App, AppContext as _, AsyncWindowContext, Context, ParentElement as _, Styled as _, WeakEntity,
    Window, div,
};
use surrealdb::types::RecordId;
use tokio::sync::broadcast::error::RecvError;

use crate::ThemeSet;
use crate::live_update::{
    CreateInfo, RecordIndex, RenderCache, apply_change, fetch_rereads, plan_change,
};
use crate::storage::Store;
use crate::storage::crud::{ProjectEntry, ProjectRecords};
use crate::storage::live::{Change, ChangeAction, LiveHub, OBSERVABLE_TABLES};

// The store directory resolution moved to `src/storage/paths.rs` (phase 5,
// shared with the CLI); re-exported here so the canvas keeps one import site.
pub use crate::storage::paths::default_store_path;

use super::{
    CanvasView, DbProjectState, LoadedProject, OpenProjectResult, show_error_dialog,
    show_open_failure, validate_loaded,
};

/// The project-tab key of a store-opened project: `db://<name>`. The open
/// projects collection is keyed by `PathBuf` (filesystem projects use their
/// directory); store projects use this synthetic key — it is stable across
/// reloads and never collides with a filesystem path.
pub fn db_project_key(name: &str) -> PathBuf {
    PathBuf::from(format!("db://{name}"))
}

/// What to do once the store is open (Phase 3b-2).
pub enum PendingStoreOp {
    /// Ingest a project directory into the store, then open it from the DB
    /// (the [`super::AUTO_OPEN_ENV`] flow).
    IngestAndOpen(PathBuf),
    /// Open a project already in the store by name.
    Open(String),
    /// Create an empty project from its title through `Store::create_project`,
    /// then open it from the DB (the New Project dialog).
    CreateAndOpen(String),
    /// List the store's projects in the picker dialog (the Open button).
    ListProjects,
}

/// One event on the bridge's merged stream.
enum BridgeEvent {
    /// A live-query change.
    Change(Change),
    /// A receiver lagged: reload the project from the store.
    Resync,
}

impl CanvasView {
    /// Ensure the store is open, then run `op`. Opens lazily on first DB
    /// use; a failure (including `LockHeld` — another process holds the
    /// engine directory) surfaces as an alert dialog per the existing error
    /// pattern, and the current state stays untouched.
    pub(crate) fn ensure_store(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        op: PendingStoreOp,
    ) {
        if self.store.is_some() {
            self.run_store_op(window, cx, op);
            return;
        }
        if self.store_open_pending {
            // One open in flight; a concurrent request is dropped (the
            // auto-open is the only startup op and the picker cannot fire
            // before the window exists).
            return;
        }
        self.store_open_pending = true;
        let path = self.store_path.clone();
        cx.spawn_in(window, async move |this, cx| {
            // Store::open awaits its bootstrap JoinHandle, which is
            // runtime-agnostic: awaiting it on the GPUI executor is safe
            // (src/storage/mod.rs documents the same pattern).
            let result = Store::open(&path).await;
            let _ = cx.update(|window, app| {
                let _ = this.update(app, |view, vcx| {
                    view.store_open_pending = false;
                    match result {
                        Ok(store) => {
                            let store = Arc::new(store);
                            view.live_hub = Some(Arc::new(LiveHub::new(&store)));
                            // Phase 4: the in-process MCP server starts
                            // alongside the store, sharing this very
                            // instance (never a second open — SurrealKV's
                            // exclusive lock forbids one). `PROTO_MCP=0`
                            // disables it; a start failure (e.g. the port is
                            // taken) is non-fatal — the canvas keeps working
                            // and stderr carries the reason.
                            #[cfg(feature = "mcp")]
                            if crate::mcp::enabled_from_env() {
                                match crate::mcp::McpServer::start(
                                    store.clone(),
                                    crate::mcp::McpServerConfig::from_env(),
                                ) {
                                    Ok(server) => {
                                        eprintln!(
                                            "proto MCP server listening on http://{}{}",
                                            server.local_addr(),
                                            crate::mcp::MCP_PATH
                                        );
                                        view.mcp_server = Some(server);
                                    }
                                    Err(error) => {
                                        eprintln!("proto MCP server not started: {error}");
                                    }
                                }
                            }
                            view.store = Some(store);
                            view.run_store_op(window, vcx, op);
                        }
                        Err(error) => {
                            show_open_failure(
                                window,
                                vcx,
                                OpenProjectResult::LoadFailed(format!(
                                    "Cannot open the project store at {}: {error}",
                                    path.display()
                                )),
                            );
                        }
                    }
                });
            });
        })
        .detach();
    }

    /// Run a pending store operation now that the store is open.
    fn run_store_op(&mut self, window: &mut Window, cx: &mut Context<Self>, op: PendingStoreOp) {
        match op {
            PendingStoreOp::IngestAndOpen(dir) => self.ingest_and_open(window, cx, dir),
            PendingStoreOp::Open(name) => self.open_project_from_store(window, cx, name),
            PendingStoreOp::CreateAndOpen(title) => self.create_project_and_open(window, cx, title),
            PendingStoreOp::ListProjects => self.list_projects_and_pick(window, cx),
        }
    }

    /// The "Open" button handler (Phase 3b-2): open the store lazily, then
    /// list its projects in the picker dialog. The dialog's import action
    /// keeps the native file picker (filesystem flow) reachable.
    pub(crate) fn open_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ensure_store(window, cx, PendingStoreOp::ListProjects);
    }

    /// The "New Project" button handler: ask for the display title only. The
    /// slug derivation, empty-project shape and write all stay in the shared
    /// [`Store::create_project`] path; this dialog only collects the title and
    /// submits it. Escape/Cancel close without touching the store.
    pub(crate) fn new_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Persistent entities are created before opening, never inside the
        // dialog builder (the WindowExt::open_dialog contract). The one-time
        // guard gives the input initial focus without stealing it back when
        // the dialog layer rebuilds.
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Project title"));
        let initial_focus = Cell::new(true);
        let weak = cx.weak_entity();
        window.open_dialog(cx, move |dialog, window, cx| {
            if initial_focus.replace(false) {
                input.update(cx, |state, state_cx| state.focus(window, state_cx));
            }

            let input_for_create = input.clone();
            let weak_for_create = weak.clone();
            let create = Button::new("confirm-new-project")
                .label("Create Project")
                .primary()
                .on_click(move |_, window, cx: &mut App| {
                    let title = input_for_create.read(cx).value().to_string();
                    window.close_dialog(cx);
                    let _ = weak_for_create.update(cx, |view, vcx| {
                        view.ensure_store(window, vcx, PendingStoreOp::CreateAndOpen(title));
                    });
                });
            let cancel = Button::new("cancel-new-project").label("Cancel").on_click(
                |_, window, cx: &mut App| {
                    window.close_dialog(cx);
                },
            );
            let content = div()
                .flex()
                .flex_col()
                .gap_3()
                .child(Label::new("Title"))
                .child(Input::new(&input))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .justify_end()
                        .gap_2()
                        .child(cancel)
                        .child(create),
                );
            dialog.title("New Project").child(content)
        });
    }

    /// Fetch `list_projects` on the store's runtime and show the picker.
    fn list_projects_and_pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(store) = self.store.clone() else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let store2 = store.clone();
            let task = store
                .runtime()
                .spawn(async move { store2.list_projects().await });
            let projects = task.await;
            let _ = cx.update(|window, app| {
                let _ = this.update(app, |view, vcx| match projects {
                    Ok(Ok(projects)) => view.show_project_picker(window, vcx, projects),
                    Ok(Err(error)) => show_open_failure(
                        window,
                        vcx,
                        OpenProjectResult::LoadFailed(error.to_string()),
                    ),
                    Err(join) => show_open_failure(
                        window,
                        vcx,
                        OpenProjectResult::LoadFailed(join.to_string()),
                    ),
                });
            });
        })
        .detach();
    }

    /// The project picker dialog: one button per store project (opening it
    /// from the DB), plus the import action that keeps the native file
    /// picker reachable. Built inline per the `WindowExt::open_dialog`
    /// contract (cheap builder, listeners capture a `WeakEntity`).
    fn show_project_picker(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        projects: Vec<ProjectEntry>,
    ) {
        let weak = cx.weak_entity();
        window.open_dialog(cx, move |dialog, _window, _cx| {
            let mut list = div().flex().flex_col().gap_1();
            if projects.is_empty() {
                list = list.child(Label::new(
                    "No projects in the store yet — import a project directory to get started.",
                ));
            }
            for project in &projects {
                let weak = weak.clone();
                let name = project.name.clone();
                let label = format!("{} ({})", project.title, project.name);
                list = list.child(
                    Button::new(format!("pick-project-{}", project.name))
                        .label(label)
                        .on_click(move |_, window, cx: &mut App| {
                            window.close_dialog(cx);
                            let _ = weak.update(cx, |view, vcx| {
                                view.ensure_store(window, vcx, PendingStoreOp::Open(name.clone()));
                            });
                        }),
                );
            }
            let weak = weak.clone();
            list = list.child(
                Button::new("import-project-directory")
                    .label("Import from directory…")
                    .on_click(move |_, window, cx: &mut App| {
                        window.close_dialog(cx);
                        let _ = weak.update(cx, |view, vcx| {
                            view.open_project_filesystem(window, vcx);
                        });
                    }),
            );
            dialog.title("Open project").child(list)
        });
    }

    /// Create an empty project through the shared storage path, then open it
    /// through the existing store-open pipeline. Creation failures get their
    /// own dialog; once created, any load/validation failure follows the same
    /// open-failure path as every other store project.
    fn create_project_and_open(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        title: String,
    ) {
        let Some(store) = self.store.clone() else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let store2 = store.clone();
            let task = store
                .runtime()
                .spawn(async move { store2.create_project(&title).await });
            let created = task.await;
            let _ = cx.update(|window, app| {
                let _ = this.update(app, |view, vcx| match created {
                    Ok(Ok(entry)) => view.open_project_from_store(window, vcx, entry.name),
                    Ok(Err(error)) => {
                        show_error_dialog(window, vcx, "Cannot create project", &error.to_string())
                    }
                    Err(join) => {
                        show_error_dialog(window, vcx, "Cannot create project", &join.to_string())
                    }
                });
            });
        })
        .detach();
    }

    /// Open a project from the store by name: `load_workspace` +
    /// `record_index` on the store's runtime, then the shared
    /// [`validate_loaded`] pipeline on the GPUI executor (pure CPU, the same
    /// work the filesystem flow does on its caller thread).
    pub(crate) fn open_project_from_store(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        name: String,
    ) {
        let Some(store) = self.store.clone() else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let loaded = load_project_state(&store, &name, None).await;
            let _ = cx.update(|window, app| {
                let _ = this.update(app, |view, vcx| {
                    apply_store_open_result(view, window, vcx, loaded);
                });
            });
        })
        .detach();
    }

    /// The [`super::AUTO_OPEN_ENV`] flow (Phase 3b-2): load the directory
    /// from the filesystem, ingest it into the store, then open it from the
    /// DB — all store work on the store's runtime (the filesystem load runs
    /// on a runtime worker thread, not on the UI executor).
    fn ingest_and_open(&mut self, window: &mut Window, cx: &mut Context<Self>, dir: PathBuf) {
        let Some(store) = self.store.clone() else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let loaded = load_project_state(&store, "", Some(dir)).await;
            let _ = cx.update(|window, app| {
                let _ = this.update(app, |view, vcx| {
                    apply_store_open_result(view, window, vcx, loaded);
                });
            });
        })
        .detach();
    }

    /// Apply a successful store open: store the project state with its
    /// live-update state and start the live bridge. Returns whether a
    /// project was stored.
    fn apply_db_open_result(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        name: &str,
        loaded: LoadedProject,
        records: &ProjectRecords,
    ) -> bool {
        let key = db_project_key(name);
        let db = DbProjectState {
            name: name.to_string(),
            index: RecordIndex::from_records(records),
            cache: std::cell::RefCell::new(RenderCache::new()),
            live_ready: false,
        };
        let stored = self.store_open_project(key.clone(), loaded, Some(db), cx);
        if stored {
            self.start_live_bridge(window, cx, key);
        }
        stored
    }

    /// Start the live bridge of a store-opened project: subscribe every
    /// observable table (on the store's runtime), merge the receivers, and
    /// process events sequentially on the GPUI executor. Once every
    /// receiver exists, re-read the project once — a receiver only sees
    /// events published after its creation, so this initial resync closes
    /// the open→subscribe window — and mark the state live-ready. The task
    /// stops when the project is closed, re-opened (generation change) or
    /// the view is gone.
    fn start_live_bridge(&mut self, window: &mut Window, cx: &mut Context<Self>, key: PathBuf) {
        let (Some(store), Some(hub)) = (self.store.clone(), self.live_hub.clone()) else {
            return;
        };
        let generation = self
            .projects
            .get(&key)
            .map(|state| state.generation)
            .unwrap_or(0);
        cx.spawn_in(window, async move |this, cx| {
            // Subscribe on the store's runtime (the LIVE SELECT is awaited
            // there); the receivers are then awaited on the GPUI executor —
            // broadcast::recv is runtime-agnostic.
            let mut receivers = Vec::new();
            for table in OBSERVABLE_TABLES {
                let hub = hub.clone();
                let subscribed = store
                    .runtime()
                    .spawn(async move { hub.subscribe(table).await })
                    .await;
                match subscribed {
                    Ok(Ok(rx)) => receivers.push(rx),
                    // One failed table must not kill the bridge; the
                    // project state stays consistent through re-reads.
                    Ok(Err(_)) | Err(_) => {}
                }
            }
            if receivers.is_empty() {
                return;
            }
            // Gapless start: a receiver only observes events published
            // after its creation, so a write landing between the open and
            // the subscriptions would never arrive. Now that every
            // receiver exists, re-read the whole project once — later
            // writes raise events, earlier ones are picked up by this
            // read — then mark the bridge ready.
            if !resync_project(&this, cx, &store, &key, generation).await {
                return;
            }
            with_view(&this, cx, |view, _| {
                if let Some(state) = view.projects.get_mut(&key)
                    && state.generation == generation
                    && let Some(db) = &mut state.db
                {
                    db.live_ready = true;
                }
            });
            let mut events = futures::stream::select_all(receivers.into_iter().map(|rx| {
                // Box::pin: select_all requires Unpin streams, and Unfold
                // holds a future.
                Box::pin(futures::stream::unfold(rx, |mut rx| async move {
                    match rx.recv().await {
                        Ok(change) => Some((BridgeEvent::Change(change), rx)),
                        Err(RecvError::Lagged(_)) => Some((BridgeEvent::Resync, rx)),
                        Err(RecvError::Closed) => None,
                    }
                }))
            }));
            while let Some(event) = events.next().await {
                let keep_going = match event {
                    BridgeEvent::Change(change) => {
                        handle_change(&this, cx, &store, &key, generation, change).await
                    }
                    BridgeEvent::Resync => {
                        resync_project(&this, cx, &store, &key, generation).await
                    }
                };
                if !keep_going {
                    break;
                }
            }
        })
        .detach();
    }
}

/// Load the open state of a project from the store on the store's runtime:
/// `load_workspace` + `record_index`, then the shared [`validate_loaded`]
/// pipeline. When `ingest_dir` is set, the directory is loaded from the
/// filesystem and ingested first (the auto-open flow); the project name
/// comes from the ingested workspace.
async fn load_project_state(
    store: &Arc<Store>,
    name: &str,
    ingest_dir: Option<PathBuf>,
) -> Result<(String, LoadedProject, ProjectRecords), OpenProjectResult> {
    let store = store.clone();
    let name = name.to_string();
    // The runtime borrow ends at the spawn statement; the task moves the
    // clone, so the JoinHandle is awaited without holding the borrow.
    let store2 = store.clone();
    // The ingested-from directory stays the project's source directory
    // (image srcs resolve against its assets_root, issue #36); a project
    // opened by name from the store has no filesystem assets.
    let source_dir = ingest_dir.clone();
    let task = store.runtime().spawn(async move {
        let store = store2;
        let name = match ingest_dir {
            Some(dir) => {
                // The filesystem load runs on a store-runtime worker
                // thread, not on the UI executor.
                let ws = crate::loader::load_project(&dir).map_err(|e| e.to_string())?;
                let name = ws
                    .project
                    .as_ref()
                    .map(|project| project.meta.id.clone())
                    .ok_or_else(|| "workspace has no project document".to_string())?;
                store
                    .ingest_workspace(&ws)
                    .await
                    .map_err(|e| e.to_string())?;
                name
            }
            None => name,
        };
        let workspace = store
            .load_workspace(&name)
            .await
            .map_err(|e| e.to_string())?;
        let records = store.record_index(&name).await.map_err(|e| e.to_string())?;
        Ok::<_, String>((name, workspace, records))
    });
    let loaded = task.await;
    match loaded {
        Ok(Ok((name, workspace, records))) => match validate_loaded(workspace, source_dir) {
            Ok(loaded) => Ok((name, loaded, records)),
            Err(failure) => Err(failure),
        },
        Ok(Err(message)) => Err(OpenProjectResult::LoadFailed(message)),
        Err(join) => Err(OpenProjectResult::LoadFailed(join.to_string())),
    }
}

/// Apply a store open result inside the window context: store the project
/// and start its bridge on success, show the matching dialog on failure.
fn apply_store_open_result(
    view: &mut CanvasView,
    window: &mut Window,
    cx: &mut Context<CanvasView>,
    result: Result<(String, LoadedProject, ProjectRecords), OpenProjectResult>,
) {
    match result {
        Ok((name, loaded, records)) => {
            if view.apply_db_open_result(window, cx, &name, loaded, &records) {
                cx.notify();
            }
        }
        Err(failure) => show_open_failure(window, cx, failure),
    }
}

/// Run `f` with the view on the GPUI executor; `None` when the window or
/// the view is gone (the bridge then stops).
fn with_view<R>(
    this: &WeakEntity<CanvasView>,
    cx: &mut AsyncWindowContext,
    f: impl FnOnce(&mut CanvasView, &mut Context<CanvasView>) -> R,
) -> Option<R> {
    cx.update(|_, app| this.update(app, f).ok()).ok().flatten()
}

/// Whether the bridge's project is still open with the generation the
/// bridge started with (a re-open assigns a fresh generation and starts a
/// new bridge; the old one stops).
fn project_current(
    this: &WeakEntity<CanvasView>,
    cx: &mut AsyncWindowContext,
    key: &PathBuf,
    generation: u64,
) -> Option<bool> {
    with_view(this, cx, |view, _| {
        view.projects
            .get(key)
            .is_some_and(|state| state.generation == generation)
    })
}

/// Deliver one live change through the update path. Returns false when the
/// bridge should stop (project closed or re-opened, view gone).
async fn handle_change(
    this: &WeakEntity<CanvasView>,
    cx: &mut AsyncWindowContext,
    store: &Arc<Store>,
    key: &PathBuf,
    generation: u64,
    change: Change,
) -> bool {
    match project_current(this, cx, key, generation) {
        Some(true) => {}
        _ => return false,
    }
    // Membership: Update/Delete route by index membership; a Create with an
    // unknown record id needs its owning project resolved first (on the
    // store's runtime, awaited through the runtime-agnostic JoinHandle).
    let known = with_view(this, cx, |view, _| {
        view.projects
            .get(key)
            .and_then(|state| state.db.as_ref())
            .is_some_and(|db| db.index.knows_record(change.table, &change.record_id))
    });
    let Some(known) = known else {
        return false;
    };
    let create = if change.action == ChangeAction::Create && !known {
        let Ok(record) = RecordId::parse_simple(&change.record_id) else {
            return true;
        };
        let store2 = store.clone();
        let table = change.table;
        let task = store
            .runtime()
            .spawn(async move { store2.record_owner(table, &record).await });
        let owner = task.await;
        match owner {
            Ok(Ok(Some((owner, name)))) => Some(CreateInfo { owner, name }),
            // Gone or unresolvable: plan_change treats it as unrelated.
            _ => None,
        }
    } else {
        None
    };
    // Plan (pure) inside the view.
    let plan = with_view(this, cx, |view, _| {
        let state = view.projects.get(key)?;
        let db = state.db.as_ref()?;
        Some(plan_change(&db.index, &change, create.as_ref()))
    });
    let Some(Some(plan)) = plan else {
        return false;
    };
    if !plan.related {
        return true;
    }
    // Re-read the affected records on the store's runtime.
    let fetched = {
        let store2 = store.clone();
        let rereads = plan.rereads.clone();
        let task = store
            .runtime()
            .spawn(async move { fetch_rereads(&store2, &rereads).await });
        task.await
    };
    let fetched = match fetched {
        Ok(Ok(fetched)) => fetched,
        // A failed re-read skips the event; the next event or a lag-driven
        // reload converges the state.
        _ => return true,
    };
    // Apply (pure mutation) inside the view, then the GPUI edges: theme
    // set, tabs, tree, notify.
    let applied = with_view(this, cx, |view, vcx| {
        let state = view.projects.get_mut(key)?;
        let db = state.db.as_mut()?;
        let outcome = apply_change(
            &mut db.index,
            &mut state.loaded.workspace,
            &mut db.cache.borrow_mut(),
            &change,
            &fetched,
        );
        if !outcome.related {
            return Some(outcome);
        }
        state.content_revision += 1;
        if outcome.themes_changed {
            // Rebuild the theme set; on failure keep the previous one (a
            // bad write must not blank the canvas).
            if let Ok(themes) = ThemeSet::new(&state.loaded.workspace.themes) {
                state.loaded.themes = themes;
            }
        }
        if outcome.project_deleted {
            view.close_project(key, vcx);
            return Some(outcome);
        }
        if outcome.chrome_changed
            && let Some(state) = view.projects.get_mut(key)
        {
            state.tabs.reset_preserving(&state.loaded.workspace);
        }
        view.sync_tree(vcx);
        // Notify only when the visible content changed: the active board's
        // repaint set, the chrome, or the theme set. Background-board
        // changes stay in the invalidated cache until their tab is shown
        // (tab switches notify themselves).
        let active_path = view
            .projects
            .get(key)
            .and_then(|state| state.tabs.active_path().map(str::to_string));
        let visible = outcome.chrome_changed
            || outcome.themes_changed
            || active_path.is_some_and(|path| outcome.repaint_boards.contains(&path));
        if visible {
            vcx.notify();
        }
        Some(outcome)
    });
    applied.is_some()
}

/// Reload a project from the store after its receiver lagged (events are
/// change hints, not state): re-read the workspace and the record index,
/// replace the state, and clear the render cache. Returns false when the
/// bridge should stop.
async fn resync_project(
    this: &WeakEntity<CanvasView>,
    cx: &mut AsyncWindowContext,
    store: &Arc<Store>,
    key: &PathBuf,
    generation: u64,
) -> bool {
    match project_current(this, cx, key, generation) {
        Some(true) => {}
        _ => return false,
    }
    let name = with_view(this, cx, |view, _| {
        view.projects
            .get(key)
            .and_then(|state| state.db.as_ref())
            .map(|db| db.name.clone())
    });
    let Some(Some(name)) = name else {
        return false;
    };
    let store2 = store.clone();
    let task = store.runtime().spawn(async move {
        let store = store2;
        let workspace = store
            .load_workspace(&name)
            .await
            .map_err(|e| e.to_string())?;
        let records = store.record_index(&name).await.map_err(|e| e.to_string())?;
        Ok::<_, String>((workspace, records))
    });
    let loaded = task.await;
    let Ok(Ok((workspace, records))) = loaded else {
        // Keep the previous state on a failed reload; the next lag or
        // event retries.
        return true;
    };
    with_view(this, cx, |view, vcx| {
        let Some(state) = view.projects.get_mut(key) else {
            return;
        };
        let Ok(themes) = ThemeSet::new(&workspace.themes) else {
            return;
        };
        // A live reload rebuilds the workspace from the store; the source
        // directory (image asset resolution, issue #36) survives it.
        let source_dir = state.loaded.source_dir.clone();
        state.loaded = LoadedProject {
            workspace,
            themes,
            source_dir,
        };
        if let Some(db) = &mut state.db {
            db.index = RecordIndex::from_records(&records);
            db.cache = std::cell::RefCell::new(RenderCache::new());
        }
        state.tabs.reset_preserving(&state.loaded.workspace);
        state.content_revision += 1;
        view.sync_tree(vcx);
        vcx.notify();
    });
    true
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn db_project_keys_are_synthetic_and_stable() {
        assert_eq!(
            db_project_key("hello-tabs"),
            PathBuf::from("db://hello-tabs")
        );
        assert_ne!(db_project_key("a"), db_project_key("b"));
        // Never collides with a filesystem directory key.
        assert_ne!(db_project_key("app"), PathBuf::from("app"));
    }
    /// Window tests: these mount a real GPUI window through
    /// `#[gpui_kit::test]` / `TestAppContext`, which exist only with
    /// gpui-kit test support (the `driver` feature). They prove the full
    /// bridge at runtime: a CRUD write on the store's tokio runtime -> a
    /// live-query event -> the bridge task on the GPUI executor -> the pure
    /// update path -> only the affected state changed.
    #[cfg(all(test, feature = "driver"))]
    mod driver_tests {
        use super::*;
        use std::time::{Duration, Instant};

        use gpui_kit::test::TestWindowExt as _;
        use gpui_kit::{AppContext as _, TestAppContext, WindowOptions};

        use crate::canvas::{drop_reference, screen_to_board_via_reference};

        use crate::loader::load_project;

        fn example_dir(name: &str) -> PathBuf {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("examples")
                .join(name)
        }

        /// Run the foreground executor until `condition` holds, yielding
        /// real time between passes so the store's tokio runtime can
        /// deliver live events to the bridge task. The condition reads
        /// view state through `cx.update` (a `TestAppContext` is not an
        /// `App`). `stage` labels the timeout message; the deadline is
        /// generous because the full driver suite runs this test under
        /// heavy parallel load.
        fn flush_until(
            cx: &mut TestAppContext,
            stage: &'static str,
            mut condition: impl FnMut(&mut TestAppContext) -> bool,
        ) {
            // The bridge task parks on the live-event receiver between
            // events; the test scheduler forbids parking by default, and
            // both executors share one dispatcher, so allow it once here.
            cx.executor().allow_parking();
            let deadline = Instant::now() + Duration::from_secs(30);
            loop {
                cx.run_until_parked();
                if condition(cx) {
                    return;
                }
                assert!(Instant::now() < deadline, "timed out waiting for {stage}");
                std::thread::sleep(Duration::from_millis(20));
            }
        }

        /// The full bridge, proven in a real (headless) window: open a
        /// project from the store, perform a CRUD write (the "agent
        /// write"), and assert the live event updated exactly the affected
        /// state through the GPUI executor.
        #[gpui_kit::test]
        async fn a_crud_write_repaints_only_the_affected_state(cx: &mut TestAppContext) {
            // The test awaits store-runtime JoinHandles and the bridge task
            // parks on the live-event receiver; the test scheduler forbids
            // parking by default, and both executors share one dispatcher,
            // so allow it before the first await.
            cx.executor().allow_parking();
            // 1. A temp store with the fixture ingested. Store::open and
            //    the JoinHandle awaits are runtime-agnostic; the test runs
            //    on the GPUI executor.
            let store_dir = tempfile::tempdir().unwrap();
            let store = Arc::new(Store::open(store_dir.path()).await.expect("open store"));
            let ws = load_project(&example_dir("hello_tabs_proto")).expect("load fixture");
            let store2 = store.clone();
            let task = store
                .runtime()
                .spawn(async move { store2.ingest_workspace(&ws).await });
            task.await.expect("ingest task").expect("ingest");

            // 2. A headless window with the real CanvasView and the store
            //    injected (the lazy open is bypassed deliberately: the
            //    test owns the store lifecycle).
            cx.update(gpui_kit::init);
            let hub = Arc::new(LiveHub::new(&store));
            let (handle, view) = cx
                .update(|cx| {
                    let store = store.clone();
                    let hub = hub.clone();
                    gpui_kit::open_window(
                        WindowOptions {
                            window_bounds: Some(gpui_kit::WindowBounds::Windowed(
                                gpui_kit::Bounds::new(
                                    Default::default(),
                                    gpui_kit::size(gpui_kit::px(1400.0), gpui_kit::px(900.0)),
                                ),
                            )),
                            ..Default::default()
                        },
                        cx,
                        move |window, cx| {
                            let view = cx.new(|cx| CanvasView::new(window, cx));
                            view.update(cx, |v, _| {
                                v.store = Some(store.clone());
                                v.live_hub = Some(hub.clone());
                                // Legacy init: fixture tests assert screen
                                // coordinates derived from scale 1.0.
                                v.test_legacy_home_init = true;
                            });
                            view
                        },
                    )
                })
                .await
                .expect("open test window");
            let handle = handle.into();

            // 3. Open the project from the DB through the production flow.
            cx.update_window(handle, |_, window, cx| {
                view.update(cx, |v, vcx| {
                    v.ensure_store(window, vcx, PendingStoreOp::Open("hello-tabs".to_string()))
                });
            })
            .unwrap();
            flush_until(cx, "the project to open", |cx| {
                cx.update(|cx| view.read(cx).active_project_state().is_some())
            });

            // 3b. Wait until the bridge has subscribed every table and run
            //     its initial resync: the agent write below must travel the
            //     targeted event path, never the open→subscribe window in
            //     which no receiver exists yet.
            flush_until(cx, "the live bridge to become ready", |cx| {
                cx.update(|cx| {
                    view.read(cx)
                        .active_project_state()
                        .and_then(|state| state.db.as_ref())
                        .is_some_and(|db| db.live_ready)
                })
            });

            // 4. Pre-fill the render cache like rendered boards would (all
            //    four placements of the fixture), so the invalidation
            //    assertions below observe the bridge's effect.
            cx.update_window(handle, |_, _, cx| {
                view.update(cx, |v, _| {
                    let state = v.active_project_state_mut().expect("project open");
                    let db = state.db.as_ref().expect("db state");
                    let mut cache = db.cache.borrow_mut();
                    for board_key in ["hello.board.json", "list.board.json"] {
                        for edge_rid in db.index.edges_of_board(board_key) {
                            cache.put_geometry(
                                edge_rid,
                                crate::live_update::CachedGeometry {
                                    board_key: board_key.to_string(),
                                    placement_id: String::new(),
                                    rect: crate::live_update::CachedRect {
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
                    }
                    assert_eq!(cache.geometry_len(), 4, "cache pre-filled");
                });
            })
            .unwrap();

            // 5. The "agent write": a frame save through the CRUD layer on
            //    the store's runtime. Capture the unrelated frame first.
            let list_title_before = cx.update(|cx| {
                let state = view.read(cx).active_project_state().expect("project open");
                state
                    .loaded
                    .workspace
                    .frames
                    .iter()
                    .find(|(key, _)| key == "list.frame.json")
                    .expect("list frame")
                    .1
                    .title
                    .clone()
            });
            let store2 = store.clone();
            let task = store.runtime().spawn(async move {
                let mut frame = store2
                    .get_frame("hello-tabs", "hello")
                    .await
                    .expect("get frame")
                    .expect("frame exists");
                frame.title = Some("Hello v2".to_string());
                store2.save_frame("hello-tabs", &frame).await
            });
            task.await.expect("write task").expect("agent write");

            // 6. The bridge delivers the live event on the GPUI executor
            //    and applies it: the hello frame's title updates.
            flush_until(cx, "the live update", |cx| {
                cx.update(|cx| {
                    view.read(cx).active_project_state().is_some_and(|state| {
                        state.loaded.workspace.frames.iter().any(|(key, frame)| {
                            key == "hello.frame.json" && frame.title.as_deref() == Some("Hello v2")
                        })
                    })
                })
            });

            // 7. Only the affected state changed: the list frame is
            //    untouched, and the render cache reflects targeted
            //    invalidation — a render recomputes the hello board's
            //    placements with the fresh frame data (their labels carry
            //    the new title), while the list board's pre-filled entries
            //    are undisturbed.
            cx.update_window(handle, |_, window, cx| {
                window.render_frame(cx);
                let state = view.read(cx).active_project_state().expect("project open");
                let list = state
                    .loaded
                    .workspace
                    .frames
                    .iter()
                    .find(|(key, _)| key == "list.frame.json")
                    .expect("list frame");
                assert_eq!(
                    list.1.title, list_title_before,
                    "the unrelated frame is untouched"
                );
                let db = state.db.as_ref().expect("db state");
                let cache = db.cache.borrow();
                for edge_rid in db.index.edges_of_board("hello.board.json") {
                    let entry = cache
                        .geometry(&edge_rid)
                        .unwrap_or_else(|| panic!("{edge_rid} recomputed after invalidation"));
                    assert!(
                        entry.rect.label.contains("Hello v2"),
                        "{edge_rid} recomputed with the fresh frame, got {:?}",
                        entry.rect.label
                    );
                }
                for edge_rid in db.index.edges_of_board("list.board.json") {
                    let entry = cache
                        .geometry(&edge_rid)
                        .unwrap_or_else(|| panic!("{edge_rid} untouched"));
                    assert_eq!(
                        entry.rect.label, "",
                        "{edge_rid} keeps its pre-filled entry (never invalidated)"
                    );
                }
            })
            .unwrap();

            // 8. Teardown: detach the store from the view; the Arc drops
            //    run the store's Drop safety net (the deterministic
            //    close() path needs sole ownership, which the running
            //    bridge task holds until the test executor teardown).
            cx.update_window(handle, |_, _, cx| {
                view.update(cx, |v, _| {
                    v.live_hub.take();
                    v.store.take();
                });
            })
            .unwrap();
        }

        /// Issue #81: the filesystem open flow ingests the picked directory
        /// into the embedded store and opens the project from the DB. This
        /// drives the same `PendingStoreOp::IngestAndOpen` that
        /// `open_project_filesystem` dispatches after the native picker
        /// returns (the picker itself stays untested, like the other
        /// dialogs). Proves the full path: filesystem load -> ingest ->
        /// load from DB -> validate -> live bridge ready.
        #[gpui_kit::test]
        async fn ingest_and_open_loads_filesystem_project_into_the_store(cx: &mut TestAppContext) {
            cx.executor().allow_parking();
            let store_dir = tempfile::tempdir().unwrap();
            let store = Arc::new(Store::open(store_dir.path()).await.expect("open store"));

            cx.update(gpui_kit::init);
            let hub = Arc::new(LiveHub::new(&store));
            let (handle, view) = cx
                .update(|cx| {
                    let store = store.clone();
                    let hub = hub.clone();
                    gpui_kit::open_window(
                        WindowOptions {
                            window_bounds: Some(gpui_kit::WindowBounds::Windowed(
                                gpui_kit::Bounds::new(
                                    Default::default(),
                                    gpui_kit::size(gpui_kit::px(1400.0), gpui_kit::px(900.0)),
                                ),
                            )),
                            ..Default::default()
                        },
                        cx,
                        move |window, cx| {
                            let view = cx.new(|cx| CanvasView::new(window, cx));
                            view.update(cx, |v, _| {
                                v.store = Some(store.clone());
                                v.live_hub = Some(hub.clone());
                                // Legacy init: fixture tests assert screen
                                // coordinates derived from scale 1.0.
                                v.test_legacy_home_init = true;
                            });
                            view
                        },
                    )
                })
                .await
                .expect("open test window");
            let handle = handle.into();

            // Dispatch the same op the filesystem picker flow dispatches
            // since issue #81: ingest the directory, then open from the DB.
            let fixture = example_dir("hello_tabs_proto");
            cx.update_window(handle, |_, window, cx| {
                view.update(cx, |v, vcx| {
                    v.ensure_store(window, vcx, PendingStoreOp::IngestAndOpen(fixture))
                });
            })
            .unwrap();

            // The project opens from the DB (not the filesystem path).
            flush_until(cx, "the ingested project to open", |cx| {
                cx.update(|cx| view.read(cx).active_project_state().is_some())
            });

            cx.update(|cx| {
                let state = view.read(cx).active_project_state().expect("project open");
                // The project key is the synthetic db:// key, not the
                // filesystem directory path.
                assert!(
                    state.db.is_some(),
                    "ingested project has DB state (editable)"
                );
                let db = state.db.as_ref().expect("db state");
                assert_eq!(db.name, "hello-tabs");
                // The source directory survives for image asset resolution.
                assert!(state.loaded.source_dir.is_some());
                // The workspace loaded from the DB matches the fixture.
                assert!(!state.loaded.workspace.boards.is_empty());
                assert!(!state.loaded.workspace.frames.is_empty());
            });

            // The live bridge becomes ready: the project is fully editable.
            flush_until(cx, "the live bridge to become ready", |cx| {
                cx.update(|cx| {
                    view.read(cx)
                        .active_project_state()
                        .and_then(|state| state.db.as_ref())
                        .is_some_and(|db| db.live_ready)
                })
            });

            // The project is also persisted in the store: a fresh load from
            // the DB returns the same workspace.
            let workspace = store
                .load_workspace("hello-tabs")
                .await
                .expect("load ingested project");
            assert!(
                crate::validate::validate_workspace(&workspace).is_empty(),
                "the ingested project validates cleanly"
            );
            assert!(!workspace.boards.is_empty());

            // Detach the store from the view; the Arc drops run the store's
            // Drop safety net, as in the bridge test above.
            cx.update_window(handle, |_, _, cx| {
                view.update(cx, |v, _| {
                    v.live_hub.take();
                    v.store.take();
                });
            })
            .unwrap();
        }

        /// The New Project store operation creates through the shared path
        /// and opens the resulting EMPTY project on its default Main board.
        /// The dialog itself stays untested here, like the native picker and
        /// the other dialogs; this drives the same PendingStoreOp its submit
        /// button dispatches.
        #[gpui_kit::test]
        async fn creating_a_project_opens_its_empty_main_board(cx: &mut TestAppContext) {
            cx.executor().allow_parking();
            let store_dir = tempfile::tempdir().unwrap();
            let store = Arc::new(Store::open(store_dir.path()).await.expect("open store"));

            cx.update(gpui_kit::init);
            let hub = Arc::new(LiveHub::new(&store));
            let (handle, view) = cx
                .update(|cx| {
                    let store = store.clone();
                    let hub = hub.clone();
                    gpui_kit::open_window(
                        WindowOptions {
                            window_bounds: Some(gpui_kit::WindowBounds::Windowed(
                                gpui_kit::Bounds::new(
                                    Default::default(),
                                    gpui_kit::size(gpui_kit::px(1400.0), gpui_kit::px(900.0)),
                                ),
                            )),
                            ..Default::default()
                        },
                        cx,
                        move |window, cx| {
                            let view = cx.new(|cx| CanvasView::new(window, cx));
                            view.update(cx, |v, _| {
                                v.store = Some(store.clone());
                                v.live_hub = Some(hub.clone());
                                // Legacy init: fixture tests assert screen
                                // coordinates derived from scale 1.0.
                                v.test_legacy_home_init = true;
                            });
                            view
                        },
                    )
                })
                .await
                .expect("open test window");
            let handle = handle.into();

            cx.update_window(handle, |_, window, cx| {
                view.update(cx, |v, vcx| {
                    v.ensure_store(
                        window,
                        vcx,
                        PendingStoreOp::CreateAndOpen("Driver Project".to_string()),
                    )
                });
            })
            .unwrap();
            flush_until(cx, "the created project to open", |cx| {
                cx.update(|cx| view.read(cx).active_project_state().is_some())
            });

            cx.update(|cx| {
                let state = view.read(cx).active_project_state().expect("project open");
                assert_eq!(state.display_name(), "Driver Project");
                assert_eq!(state.tabs.labels(), &["Main".to_string()]);
                assert_eq!(state.tabs.active_path(), Some("main.board.json"));
                assert_eq!(
                    state.db.as_ref().expect("store project").name,
                    "driver-project"
                );
                assert!(state.loaded.workspace.frames.is_empty());
                assert!(state.loaded.workspace.themes.is_empty());
                assert!(state.loaded.workspace.boards[0].1.frames.is_empty());
            });
            let workspace = store
                .load_workspace("driver-project")
                .await
                .expect("load created project");
            assert!(
                crate::validate::validate_workspace(&workspace).is_empty(),
                "the canvas-created project validates cleanly"
            );

            // Detach the store from the view; the Arc drops run the store's
            // Drop safety net, as in the bridge test above.
            cx.update_window(handle, |_, _, cx| {
                view.update(cx, |v, _| {
                    v.live_hub.take();
                    v.store.take();
                });
            })
            .unwrap();
        }

        /// Helper: open a headless window with the hello_tabs fixture
        /// ingested into a temp store and the project open from the DB.
        /// Returns (window_handle, view, store, store_dir) — store_dir must
        /// be kept alive for the test duration.
        async fn open_fixture_project(
            cx: &mut TestAppContext,
        ) -> (
            gpui_kit::AnyWindowHandle,
            gpui_kit::Entity<CanvasView>,
            Arc<Store>,
            tempfile::TempDir,
        ) {
            open_fixture_project_named(cx, "hello_tabs_proto", "hello-tabs").await
        }

        /// The named-fixture form of [`open_fixture_project`]: ingest
        /// `examples/<example>` into a temp store and open project
        /// `<project>` from the DB.
        async fn open_fixture_project_named(
            cx: &mut TestAppContext,
            example: &str,
            project: &str,
        ) -> (
            gpui_kit::AnyWindowHandle,
            gpui_kit::Entity<CanvasView>,
            Arc<Store>,
            tempfile::TempDir,
        ) {
            cx.executor().allow_parking();
            let store_dir = tempfile::tempdir().unwrap();
            let store = Arc::new(Store::open(store_dir.path()).await.expect("open store"));
            let ws = load_project(&example_dir(example)).expect("load fixture");
            let store2 = store.clone();
            let task = store
                .runtime()
                .spawn(async move { store2.ingest_workspace(&ws).await });
            task.await.expect("ingest task").expect("ingest");

            cx.update(gpui_kit::init);
            let hub = Arc::new(LiveHub::new(&store));
            let project = project.to_string();
            let (handle, view) = cx
                .update(|cx| {
                    let store = store.clone();
                    let hub = hub.clone();
                    gpui_kit::open_window(
                        WindowOptions {
                            window_bounds: Some(gpui_kit::WindowBounds::Windowed(
                                gpui_kit::Bounds::new(
                                    Default::default(),
                                    gpui_kit::size(gpui_kit::px(1400.0), gpui_kit::px(900.0)),
                                ),
                            )),
                            ..Default::default()
                        },
                        cx,
                        move |window, cx| {
                            let view = cx.new(|cx| CanvasView::new(window, cx));
                            view.update(cx, |v, _| {
                                v.store = Some(store.clone());
                                v.live_hub = Some(hub.clone());
                                // Legacy init: fixture tests assert screen
                                // coordinates derived from scale 1.0.
                                v.test_legacy_home_init = true;
                            });
                            view
                        },
                    )
                })
                .await
                .expect("open test window");
            let handle = handle.into();

            cx.update_window(handle, |_, window, cx| {
                view.update(cx, |v, vcx| {
                    v.ensure_store(window, vcx, PendingStoreOp::Open(project.clone()))
                });
            })
            .unwrap();
            flush_until(cx, "the project to open", |cx| {
                cx.update(|cx| view.read(cx).active_project_state().is_some())
            });
            flush_until(cx, "the live bridge to become ready", |cx| {
                cx.update(|cx| {
                    view.read(cx)
                        .active_project_state()
                        .and_then(|state| state.db.as_ref())
                        .is_some_and(|db| db.live_ready)
                })
            });
            (handle, view, store, store_dir)
        }

        /// Insert persists a new frame record and a places edge; the live
        /// bridge delivers both and the workspace reflects them.
        #[gpui_kit::test]
        async fn insert_primitive_persists_frame_and_placement(cx: &mut TestAppContext) {
            let (handle, view, store, _dir) = open_fixture_project(cx).await;

            cx.update_window(handle, |_, window, cx| {
                view.update(cx, |v, vcx| {
                    v.insert_primitive("button".to_string(), window, vcx)
                });
            })
            .unwrap();

            // The live bridge delivers the new frame + places edge.
            flush_until(cx, "the inserted frame to appear", |cx| {
                cx.update(|cx| {
                    view.read(cx).active_project_state().is_some_and(|state| {
                        state
                            .loaded
                            .workspace
                            .frames
                            .iter()
                            .any(|(_, f)| f.id.starts_with("button-"))
                    })
                })
            });

            // The store has the frame record and the places edge.
            let records = store
                .record_index("hello-tabs")
                .await
                .expect("record index");
            assert!(
                records
                    .frames
                    .iter()
                    .any(|(_, name)| name.starts_with("button-")),
                "frame record exists in the store"
            );
            let workspace = store
                .load_workspace("hello-tabs")
                .await
                .expect("load workspace");
            let board = workspace
                .boards
                .iter()
                .find(|(p, _)| p == "hello.board.json")
                .map(|(_, b)| b)
                .expect("hello board");
            assert!(
                board.frames.iter().any(|p| p.id.starts_with("button-")),
                "placement edge exists on the board"
            );
            // The inserted frame validates cleanly (a11y.label present).
            assert!(
                crate::validate::validate_workspace(&workspace).is_empty(),
                "the workspace with the inserted primitive validates"
            );

            cx.update_window(handle, |_, _, cx| {
                view.update(cx, |v, _| {
                    v.live_hub.take();
                    v.store.take();
                });
            })
            .unwrap();
        }

        /// Issue #91: dragging a primitive from the Primitives panel to
        /// empty board space inserts a new frame + placement at the drop
        /// position and persists both to the Store. The drag runs through
        /// GPUI's native in-window drag and drop — the panel row is the
        /// drag source (carrying the kind name), the canvas region the
        /// drop target — driven by synthetic pointer events.
        #[gpui_kit::test]
        async fn drag_drop_primitive_persists_frame_and_placement(cx: &mut TestAppContext) {
            let (handle, view, store, _dir) = open_fixture_project(cx).await;

            // Settle the board (scroll bounds resolved, home offset
            // applied, placement screen rects published) and compute the
            // drag endpoints from live geometry: the panel row center as
            // the source, a board-background point inside the scroll
            // viewport (outside every placement rect) as the drop target.
            let (from, to, expected_position, scale) = cx
                .update_window(handle, |_, window, cx| {
                    let mut last_offset = None;
                    for _ in 0..16 {
                        window.render_frame(cx);
                        let offset = view
                            .read(cx)
                            .scroll_handle_read("hello.board.json")
                            .map(|h| h.offset());
                        let hits_ready = view
                            .read(cx)
                            .active_project_state()
                            .is_some_and(|s| !s.selection_hits.borrow().is_empty());
                        if hits_ready && offset.is_some() && offset == last_offset {
                            break;
                        }
                        last_offset = offset;
                    }
                    window.render_frame(cx);

                    let row = window.find("primitive-row-button");
                    let from = row.bounds().center();

                    let state = view
                        .read(cx)
                        .active_project_state()
                        .expect("active project");
                    let hits = state.selection_hits.borrow().clone();
                    let scroll = view
                        .read(cx)
                        .scroll_handle_read("hello.board.json")
                        .expect("scroll handle");
                    let bounds = scroll.bounds();
                    let scale = state.viewports.get_or_default("hello.board.json").scale();
                    let (_, board) = state
                        .loaded
                        .workspace
                        .boards
                        .iter()
                        .find(|(p, _)| p == "hello.board.json")
                        .expect("hello board");

                    // Board-background point: inside the scroll viewport,
                    // outside every placement rect, away from the
                    // bottom-right reset-view button.
                    let mut drop = None;
                    'outer: for y_frac in [0.5f32, 0.25, 0.75, 0.1, 0.9] {
                        for inset in [24f32, 64.0, 128.0] {
                            let at = gpui_kit::point(
                                gpui_kit::px(
                                    bounds.origin.x.as_f32() + bounds.size.width.as_f32() - inset,
                                ),
                                gpui_kit::px(
                                    bounds.origin.y.as_f32() + bounds.size.height.as_f32() * y_frac,
                                ),
                            );
                            let near_reset_button = at.x.as_f32()
                                > bounds.origin.x.as_f32() + bounds.size.width.as_f32() - 56.0
                                && at.y.as_f32()
                                    > bounds.origin.y.as_f32() + bounds.size.height.as_f32() - 56.0;
                            if bounds.contains(&at)
                                && !near_reset_button
                                && hits.iter().all(|(_, r)| !r.contains(&at))
                            {
                                drop = Some(at);
                                break 'outer;
                            }
                        }
                    }
                    let to = drop.expect("precondition: no board-background point");

                    // The board position the handler must compute for this
                    // drop point (same pure helpers, so this asserts the
                    // wiring; the helpers themselves are unit-tested).
                    let (ref_board_pos, ref_screen_origin) =
                        drop_reference(&hits, board).expect("reference placement");
                    let (x, y) = screen_to_board_via_reference(
                        (to.x.as_f32(), to.y.as_f32()),
                        ref_board_pos,
                        ref_screen_origin,
                        scale,
                    );
                    (from, to, (x.round() as i64, y.round() as i64), scale)
                })
                .unwrap();

            // The drag itself: native pointer dispatch through GPUI's
            // drag-and-drop machinery.
            cx.update_window(handle, |_, window, cx| {
                window.drag(from, to, cx);
            })
            .unwrap();

            // The live bridge delivers the new frame + places edge.
            flush_until(cx, "the dropped frame to appear", |cx| {
                cx.update(|cx| {
                    view.read(cx).active_project_state().is_some_and(|state| {
                        state
                            .loaded
                            .workspace
                            .frames
                            .iter()
                            .any(|(_, f)| f.id.starts_with("button-"))
                    })
                })
            });

            // Persistence is proven by polling the STORE directly until
            // the async write lands.
            cx.executor().allow_parking();
            let deadline = Instant::now() + Duration::from_secs(30);
            let persisted = loop {
                cx.run_until_parked();
                let workspace = store
                    .load_workspace("hello-tabs")
                    .await
                    .expect("load workspace");
                let found = workspace
                    .boards
                    .iter()
                    .find(|(p, _)| p == "hello.board.json")
                    .and_then(|(_, b)| b.frames.iter().find(|p| p.id.starts_with("button-")))
                    .map(|p| (p.id.clone(), p.position.x, p.position.y));
                if let Some(found) = found {
                    break found;
                }
                assert!(
                    Instant::now() < deadline,
                    "timed out waiting for the dropped placement to persist in the store"
                );
                std::thread::sleep(Duration::from_millis(20));
            };
            assert_eq!(
                (persisted.1, persisted.2),
                expected_position,
                "the drop position persisted"
            );

            // Wait for the live bridge to deliver the places edge to the
            // in-memory board (the store write lands before the bridge
            // processes the event).
            flush_until(cx, "the dropped placement to appear on the board", |cx| {
                cx.update(|cx| {
                    view.read(cx).active_project_state().is_some_and(|state| {
                        state
                            .loaded
                            .workspace
                            .boards
                            .iter()
                            .find(|(p, _)| p == "hello.board.json")
                            .is_some_and(|(_, b)| b.frames.iter().any(|p| p.id == persisted.0))
                    })
                })
            });

            // Independent of the conversion formula: the dropped placement
            // must RENDER at the drop point (the canvas engine's own
            // published screen rect), within the integer-rounding
            // tolerance of the board position.
            cx.update_window(handle, |_, window, cx| {
                window.render_frame(cx);
                let state = view.read(cx).active_project_state().expect("active project");
                let hits = state.selection_hits.borrow().clone();
                let (_, rect) = hits
                    .iter()
                    .find(|(id, _)| id == &persisted.0)
                    .expect("dropped placement publishes a screen rect");
                let tolerance = 0.5 * scale + 1.0;
                let dx = (rect.origin.x.as_f32() - to.x.as_f32()).abs();
                let dy = (rect.origin.y.as_f32() - to.y.as_f32()).abs();
                assert!(
                    dx <= tolerance && dy <= tolerance,
                    "dropped placement renders at the drop point: rect {rect:?}, drop {to:?}, tolerance {tolerance}"
                );
            })
            .unwrap();

            cx.update_window(handle, |_, _, cx| {
                view.update(cx, |v, _| {
                    v.live_hub.take();
                    v.store.take();
                });
            })
            .unwrap();
        }

        /// Issue #91 regression: a plain click on a panel row (no pointer
        /// movement, so no drag starts) still inserts through the click
        /// path — the drag source must not hijack clicks.
        #[gpui_kit::test]
        async fn click_primitive_row_still_inserts(cx: &mut TestAppContext) {
            let (handle, view, store, _dir) = open_fixture_project(cx).await;

            cx.update_window(handle, |_, window, cx| {
                window.render_frame(cx);
                window.click("primitive-row-button", cx);
            })
            .unwrap();

            flush_until(cx, "the clicked frame to appear", |cx| {
                cx.update(|cx| {
                    view.read(cx).active_project_state().is_some_and(|state| {
                        state
                            .loaded
                            .workspace
                            .frames
                            .iter()
                            .any(|(_, f)| f.id.starts_with("button-"))
                    })
                })
            });

            // The store has the frame record and the places edge.
            let records = store
                .record_index("hello-tabs")
                .await
                .expect("record index");
            assert!(
                records
                    .frames
                    .iter()
                    .any(|(_, name)| name.starts_with("button-")),
                "frame record exists in the store"
            );
            let workspace = store
                .load_workspace("hello-tabs")
                .await
                .expect("load workspace");
            let board = workspace
                .boards
                .iter()
                .find(|(p, _)| p == "hello.board.json")
                .map(|(_, b)| b)
                .expect("hello board");
            assert!(
                board.frames.iter().any(|p| p.id.starts_with("button-")),
                "placement edge exists on the board"
            );

            cx.update_window(handle, |_, _, cx| {
                view.update(cx, |v, _| {
                    v.live_hub.take();
                    v.store.take();
                });
            })
            .unwrap();
        }

        /// Delete persists via unrelate_place: the places edge is removed
        /// and the live bridge updates the workspace.
        #[gpui_kit::test]
        async fn delete_selection_removes_placement_edge(cx: &mut TestAppContext) {
            let (handle, view, store, _dir) = open_fixture_project(cx).await;

            // Select the first placement on the active board, then delete.
            cx.update_window(handle, |_, window, cx| {
                view.update(cx, |v, vcx| {
                    let board_path = v
                        .active_project_state()
                        .and_then(|s| s.tabs.active_path().map(str::to_string))
                        .expect("active board");
                    if let Some(state) = v.active_project_state_mut() {
                        state.tree.entry(board_path).or_default().selection =
                            Some(crate::canvas::tree_model::SelectionId::Placement(
                                "hello-mobile".to_string(),
                            ));
                    }
                    v.delete_selection(window, vcx);
                });
            })
            .unwrap();

            flush_until(cx, "the placement to be removed", |cx| {
                cx.update(|cx| {
                    view.read(cx).active_project_state().is_some_and(|state| {
                        let board = state
                            .loaded
                            .workspace
                            .boards
                            .iter()
                            .find(|(p, _)| p == "hello.board.json")
                            .map(|(_, b)| b);
                        board.is_some_and(|b| !b.frames.iter().any(|p| p.id == "hello-mobile"))
                    })
                })
            });

            // The store no longer has the places edge.
            let workspace = store
                .load_workspace("hello-tabs")
                .await
                .expect("load workspace");
            let board = workspace
                .boards
                .iter()
                .find(|(p, _)| p == "hello.board.json")
                .map(|(_, b)| b)
                .expect("hello board");
            assert!(
                !board.frames.iter().any(|p| p.id == "hello-mobile"),
                "places edge removed from the store"
            );

            cx.update_window(handle, |_, _, cx| {
                view.update(cx, |v, _| {
                    v.live_hub.take();
                    v.store.take();
                });
            })
            .unwrap();
        }

        /// Move persists via relate_place upsert: the places edge carries
        /// the new position. The commit applies optimistically to the
        /// workspace (no blink back on release); the store poll below
        /// proves the async write lands.
        #[gpui_kit::test]
        async fn move_placement_persists_new_position(cx: &mut TestAppContext) {
            let (handle, view, store, _dir) = open_fixture_project(cx).await;

            cx.update_window(handle, |_, window, cx| {
                view.update(cx, |v, vcx| {
                    let drag = crate::canvas::DragState {
                        placement_id: "hello-mobile".to_string(),
                        board_path: "hello.board.json".to_string(),
                        start_mouse: gpui_kit::point(gpui_kit::px(0.0), gpui_kit::px(0.0)),
                        start_placement_pos: (0.0, 0.0),
                        delta: (120.0, 80.0),
                        moved: true,
                    };
                    v.commit_placement_move(drag, window, vcx);
                });
            })
            .unwrap();

            // The optimistic apply satisfies any workspace-based
            // condition instantly, so persistence is proven by polling
            // the STORE directly until the async write lands.
            cx.executor().allow_parking();
            let deadline = Instant::now() + Duration::from_secs(30);
            let persisted = loop {
                cx.run_until_parked();
                let workspace = store
                    .load_workspace("hello-tabs")
                    .await
                    .expect("load workspace");
                let pos = workspace
                    .boards
                    .iter()
                    .find(|(p, _)| p == "hello.board.json")
                    .and_then(|(_, b)| b.frames.iter().find(|p| p.id == "hello-mobile"))
                    .map(|p| (p.position.x, p.position.y));
                if pos == Some((120, 80)) {
                    break pos;
                }
                assert!(
                    Instant::now() < deadline,
                    "timed out waiting for the moved position to persist in the store"
                );
                std::thread::sleep(Duration::from_millis(20));
            };
            assert_eq!(persisted, Some((120, 80)), "position persisted");

            cx.update_window(handle, |_, _, cx| {
                view.update(cx, |v, _| {
                    v.live_hub.take();
                    v.store.take();
                });
            })
            .unwrap();
        }

        /// Resize persists via relate_place upsert: the places edge carries
        /// the viewport override. The commit applies optimistically to the
        /// workspace (no blink back on release); the store poll below
        /// proves the async write lands.
        #[gpui_kit::test]
        async fn resize_placement_persists_viewport_override(cx: &mut TestAppContext) {
            let (handle, view, store, _dir) = open_fixture_project(cx).await;

            cx.update_window(handle, |_, window, cx| {
                view.update(cx, |v, vcx| {
                    let resize = crate::canvas::ResizeState {
                        placement_id: "hello-mobile".to_string(),
                        board_path: "hello.board.json".to_string(),
                        handle: crate::canvas::ResizeHandle::BottomRight,
                        start_mouse: gpui_kit::point(gpui_kit::px(0.0), gpui_kit::px(0.0)),
                        start_rect: (0.0, 0.0, 390.0, 844.0),
                        delta: (110.0, 56.0),
                        moved: true,
                    };
                    v.commit_placement_resize(resize, window, vcx);
                });
            })
            .unwrap();

            // The optimistic apply satisfies any workspace-based
            // condition instantly, so persistence is proven by polling
            // the STORE directly until the async write lands.
            cx.executor().allow_parking();
            let deadline = Instant::now() + Duration::from_secs(30);
            let persisted = loop {
                cx.run_until_parked();
                let workspace = store
                    .load_workspace("hello-tabs")
                    .await
                    .expect("load workspace");
                let vp = workspace
                    .boards
                    .iter()
                    .find(|(p, _)| p == "hello.board.json")
                    .and_then(|(_, b)| b.frames.iter().find(|p| p.id == "hello-mobile"))
                    .and_then(|p| p.viewport.clone());
                if vp
                    == Some(crate::Viewport::Size {
                        width: 500,
                        height: 900,
                    })
                {
                    break vp;
                }
                assert!(
                    Instant::now() < deadline,
                    "timed out waiting for the resized viewport to persist in the store"
                );
                std::thread::sleep(Duration::from_millis(20));
            };
            assert_eq!(
                persisted,
                Some(crate::Viewport::Size {
                    width: 500,
                    height: 900
                }),
                "viewport override persisted"
            );

            cx.update_window(handle, |_, _, cx| {
                view.update(cx, |v, _| {
                    v.live_hub.take();
                    v.store.take();
                });
            })
            .unwrap();
        }

        /// Issue #89: an invalid inspector position edit shows the inline
        /// error and persists nothing; a valid edit applies optimistically
        /// and persists through relate_place. Persistence is proven by
        /// polling the STORE directly (the optimistic apply satisfies any
        /// workspace-based condition instantly).
        #[gpui_kit::test]
        async fn inspector_position_edit_rejects_invalid_and_persists_valid(
            cx: &mut TestAppContext,
        ) {
            let (handle, view, store, _dir) = open_fixture_project(cx).await;

            // Invalid input: inline error, no optimistic apply, no write.
            cx.update_window(handle, |_, _, cx| {
                view.update(cx, |v, vcx| {
                    v.update_placement_position(
                        "hello-mobile",
                        crate::canvas::panels::PositionAxis::X,
                        "abc".to_string(),
                        vcx,
                    );
                });
            })
            .unwrap();
            cx.update(|cx| {
                let view = view.read(cx);
                let error = view.inspector_error.as_ref().expect("inline error");
                assert_eq!(error.subject, "placement/hello-mobile");
                assert_eq!(error.field, "x");
                assert!(error.message.contains("abc"), "got: {}", error.message);
                // The workspace position is untouched (no optimistic apply).
                let state = view.active_project_state().expect("active project");
                let position = state
                    .loaded
                    .workspace
                    .boards
                    .iter()
                    .find(|(p, _)| p == "hello.board.json")
                    .and_then(|(_, b)| b.frames.iter().find(|p| p.id == "hello-mobile"))
                    .map(|p| (p.position.x, p.position.y));
                assert_eq!(position, Some((0, 0)), "invalid edit changed nothing");
            });

            // Nothing reaches the store either: give the (never-spawned)
            // write every chance to land, then read the store.
            cx.executor().allow_parking();
            for _ in 0..25 {
                cx.run_until_parked();
                std::thread::sleep(Duration::from_millis(20));
            }
            let workspace = store
                .load_workspace("hello-tabs")
                .await
                .expect("load workspace");
            let position = workspace
                .boards
                .iter()
                .find(|(p, _)| p == "hello.board.json")
                .and_then(|(_, b)| b.frames.iter().find(|p| p.id == "hello-mobile"))
                .map(|p| (p.position.x, p.position.y));
            assert_eq!(position, Some((0, 0)), "invalid edit persisted nothing");

            // Valid input: optimistic apply now, store write lands async.
            cx.update_window(handle, |_, _, cx| {
                view.update(cx, |v, vcx| {
                    v.update_placement_position(
                        "hello-mobile",
                        crate::canvas::panels::PositionAxis::X,
                        "120".to_string(),
                        vcx,
                    );
                });
            })
            .unwrap();
            cx.update(|cx| {
                let view = view.read(cx);
                assert!(
                    view.inspector_error.is_none(),
                    "valid edit clears the error"
                );
                let state = view.active_project_state().expect("active project");
                let position = state
                    .loaded
                    .workspace
                    .boards
                    .iter()
                    .find(|(p, _)| p == "hello.board.json")
                    .and_then(|(_, b)| b.frames.iter().find(|p| p.id == "hello-mobile"))
                    .map(|p| (p.position.x, p.position.y));
                assert_eq!(position, Some((120, 0)), "optimistic apply landed");
            });

            let deadline = Instant::now() + Duration::from_secs(30);
            let persisted = loop {
                cx.run_until_parked();
                let workspace = store
                    .load_workspace("hello-tabs")
                    .await
                    .expect("load workspace");
                let pos = workspace
                    .boards
                    .iter()
                    .find(|(p, _)| p == "hello.board.json")
                    .and_then(|(_, b)| b.frames.iter().find(|p| p.id == "hello-mobile"))
                    .map(|p| (p.position.x, p.position.y));
                if pos == Some((120, 0)) {
                    break pos;
                }
                assert!(
                    Instant::now() < deadline,
                    "timed out waiting for the inspector position edit to persist"
                );
                std::thread::sleep(Duration::from_millis(20));
            };
            assert_eq!(persisted, Some((120, 0)), "position persisted");

            cx.update_window(handle, |_, _, cx| {
                view.update(cx, |v, _| {
                    v.live_hub.take();
                    v.store.take();
                });
            })
            .unwrap();
        }

        /// Issue #89: a primitive node-prop edit validates against the typed
        /// props contract (a token ref must stay a `$...` ref) and persists
        /// valid edits through save_frame.
        #[gpui_kit::test]
        async fn inspector_primitive_prop_edit_rejects_invalid_and_persists_valid(
            cx: &mut TestAppContext,
        ) {
            let (handle, view, store, _dir) = open_fixture_project(cx).await;

            // Invalid: `size` is a token ref; "bogus" violates the contract.
            cx.update_window(handle, |_, _, cx| {
                view.update(cx, |v, vcx| {
                    v.update_node_prop(
                        "hello-mobile",
                        "hello-text",
                        "size",
                        "bogus".to_string(),
                        vcx,
                    );
                });
            })
            .unwrap();
            cx.update(|cx| {
                let view = view.read(cx);
                let error = view.inspector_error.as_ref().expect("inline error");
                assert_eq!(error.subject, "node/hello-mobile/hello-text");
                assert_eq!(error.field, "size");
                assert!(
                    error.message.contains("token reference"),
                    "got: {}",
                    error.message
                );
            });

            // Nothing persists.
            cx.executor().allow_parking();
            for _ in 0..25 {
                cx.run_until_parked();
                std::thread::sleep(Duration::from_millis(20));
            }
            let workspace = store
                .load_workspace("hello-tabs")
                .await
                .expect("load workspace");
            let size = hello_text_size(&workspace);
            assert_eq!(
                size.as_deref(),
                Some("$text.xl"),
                "invalid edit persisted nothing"
            );

            // Valid: `content` is a plain string prop.
            cx.update_window(handle, |_, _, cx| {
                view.update(cx, |v, vcx| {
                    v.update_node_prop(
                        "hello-mobile",
                        "hello-text",
                        "content",
                        "Hello, proto!".to_string(),
                        vcx,
                    );
                });
            })
            .unwrap();
            cx.update(|cx| {
                assert!(
                    view.read(cx).inspector_error.is_none(),
                    "valid edit clears the error"
                );
            });

            let deadline = Instant::now() + Duration::from_secs(30);
            let persisted = loop {
                cx.run_until_parked();
                let workspace = store
                    .load_workspace("hello-tabs")
                    .await
                    .expect("load workspace");
                let content = hello_text_content(&workspace);
                if content.as_deref() == Some("Hello, proto!") {
                    break content;
                }
                assert!(
                    Instant::now() < deadline,
                    "timed out waiting for the inspector prop edit to persist"
                );
                std::thread::sleep(Duration::from_millis(20));
            };
            assert_eq!(persisted.as_deref(), Some("Hello, proto!"));

            cx.update_window(handle, |_, _, cx| {
                view.update(cx, |v, _| {
                    v.live_hub.take();
                    v.store.take();
                });
            })
            .unwrap();
        }

        /// Issue #89: a component-instance prop edit validates against the
        /// component's props_schema (frame-local registry) and persists
        /// valid edits through save_frame.
        #[gpui_kit::test]
        async fn inspector_component_prop_edit_rejects_invalid_and_persists_valid(
            cx: &mut TestAppContext,
        ) {
            let (handle, view, store, _dir) =
                open_fixture_project_named(cx, "component_catalog_proto", "component-catalog")
                    .await;

            // Invalid: `dot` is a bool prop; "maybe" is not a boolean.
            cx.update_window(handle, |_, _, cx| {
                view.update(cx, |v, vcx| {
                    v.update_node_prop(
                        "catalog-desktop",
                        "topbar-badge",
                        "dot",
                        "maybe".to_string(),
                        vcx,
                    );
                });
            })
            .unwrap();
            cx.update(|cx| {
                let view = view.read(cx);
                let error = view.inspector_error.as_ref().expect("inline error");
                assert_eq!(error.subject, "node/catalog-desktop/topbar-badge");
                assert_eq!(error.field, "dot");
                assert!(error.message.contains("boolean"), "got: {}", error.message);
            });

            // Nothing persists.
            cx.executor().allow_parking();
            for _ in 0..25 {
                cx.run_until_parked();
                std::thread::sleep(Duration::from_millis(20));
            }
            let workspace = store
                .load_workspace("component-catalog")
                .await
                .expect("load workspace");
            let dot = badge_prop(&workspace, "dot");
            assert_eq!(
                dot,
                Some(crate::IrValue::Bool(false)),
                "invalid edit persisted nothing"
            );

            // Valid: `label` is a string prop. The two valid edits are
            // sequenced with a store poll between them: each save writes
            // the WHOLE frame, so two in-flight writes could land out of
            // order (a known last-writer-wins limitation of the
            // clone-mutate-save pattern, same as insert_primitive).
            cx.update_window(handle, |_, _, cx| {
                view.update(cx, |v, vcx| {
                    v.update_node_prop(
                        "catalog-desktop",
                        "topbar-badge",
                        "label",
                        "Updated badge".to_string(),
                        vcx,
                    );
                });
            })
            .unwrap();
            cx.update(|cx| {
                assert!(
                    view.read(cx).inspector_error.is_none(),
                    "valid edit clears the error"
                );
            });

            let deadline = Instant::now() + Duration::from_secs(30);
            loop {
                cx.run_until_parked();
                let workspace = store
                    .load_workspace("component-catalog")
                    .await
                    .expect("load workspace");
                if badge_prop(&workspace, "label")
                    == Some(crate::IrValue::Str("Updated badge".into()))
                {
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "timed out waiting for the inspector label edit to persist"
                );
                std::thread::sleep(Duration::from_millis(20));
            }

            // Valid: `dot` accepts "true" (bool schema entry).
            cx.update_window(handle, |_, _, cx| {
                view.update(cx, |v, vcx| {
                    v.update_node_prop(
                        "catalog-desktop",
                        "topbar-badge",
                        "dot",
                        "true".to_string(),
                        vcx,
                    );
                });
            })
            .unwrap();

            let deadline = Instant::now() + Duration::from_secs(30);
            let persisted = loop {
                cx.run_until_parked();
                let workspace = store
                    .load_workspace("component-catalog")
                    .await
                    .expect("load workspace");
                let label = badge_prop(&workspace, "label");
                let dot = badge_prop(&workspace, "dot");
                if label == Some(crate::IrValue::Str("Updated badge".into()))
                    && dot == Some(crate::IrValue::Bool(true))
                {
                    break (label, dot);
                }
                assert!(
                    Instant::now() < deadline,
                    "timed out waiting for the inspector component prop edits to persist"
                );
                std::thread::sleep(Duration::from_millis(20));
            };
            assert_eq!(
                persisted.0,
                Some(crate::IrValue::Str("Updated badge".into())),
                "the first edit survives the second save"
            );
            assert_eq!(persisted.1, Some(crate::IrValue::Bool(true)));

            cx.update_window(handle, |_, _, cx| {
                view.update(cx, |v, _| {
                    v.live_hub.take();
                    v.store.take();
                });
            })
            .unwrap();
        }

        /// The `hello-text` node's `content` prop in the hello frame.
        fn hello_text_content(workspace: &crate::Workspace) -> Option<String> {
            let (_, frame) = workspace
                .frames
                .iter()
                .find(|(key, _)| key == "hello.frame.json")?;
            let node = crate::canvas::panels::find_node(&frame.root, "hello-text")?;
            let crate::Props::Primitive(crate::PrimitiveProps::Text(text)) = &node.props else {
                return None;
            };
            match &text.content {
                crate::Prop::Value(content) => Some(content.clone()),
                _ => None,
            }
        }

        /// The `hello-text` node's `size` token ref in the hello frame.
        fn hello_text_size(workspace: &crate::Workspace) -> Option<String> {
            let (_, frame) = workspace
                .frames
                .iter()
                .find(|(key, _)| key == "hello.frame.json")?;
            let node = crate::canvas::panels::find_node(&frame.root, "hello-text")?;
            let crate::Props::Primitive(crate::PrimitiveProps::Text(text)) = &node.props else {
                return None;
            };
            match &text.size {
                Some(crate::Prop::Value(token)) => Some(token.as_str().to_string()),
                _ => None,
            }
        }

        /// One prop of the `topbar-badge` component instance in the catalog
        /// frame.
        fn badge_prop(workspace: &crate::Workspace, name: &str) -> Option<crate::IrValue> {
            let (_, frame) = workspace
                .frames
                .iter()
                .find(|(key, _)| key == "catalog.frame.json")?;
            let node = crate::canvas::panels::find_node(&frame.root, "topbar-badge")?;
            let crate::Props::Component(map) = &node.props else {
                return None;
            };
            map.get(name).cloned()
        }

        /// Issue #89: the Inspector panel renders the editable fields of
        /// the selected subject without panicking — a placement selection
        /// renders the x/y inputs, a node selection renders the prop
        /// inputs (the InputState entities are created lazily on first
        /// render). Smoke test for the panel render path; the edit
        /// behavior itself is proven by the tests above.
        #[gpui_kit::test]
        async fn inspector_panel_renders_editable_fields_for_selection(cx: &mut TestAppContext) {
            let (handle, view, _store, _dir) = open_fixture_project(cx).await;

            cx.update_window(handle, |_, window, cx| {
                // Placement selection: x/y position inputs render.
                view.update(cx, |v, vcx| {
                    if let Some(state) = v.active_project_state_mut() {
                        state
                            .tree
                            .entry("hello.board.json".to_string())
                            .or_default()
                            .selection = Some(crate::canvas::tree_model::SelectionId::Placement(
                            "hello-mobile".into(),
                        ));
                    }
                    vcx.notify();
                });
                window.render_frame(cx);
                {
                    let subject = view.read(cx).inspector_subject();
                    assert!(
                        matches!(
                            subject,
                            crate::canvas::panels::InspectorSubject::Placement { .. }
                        ),
                        "got: {subject:?}"
                    );
                }

                // Node selection: the prop inputs render.
                view.update(cx, |v, vcx| {
                    if let Some(state) = v.active_project_state_mut() {
                        state
                            .tree
                            .entry("hello.board.json".to_string())
                            .or_default()
                            .selection = Some(crate::canvas::tree_model::SelectionId::Node {
                            placement: "hello-mobile".into(),
                            node: "hello-text".into(),
                        });
                    }
                    vcx.notify();
                });
                window.render_frame(cx);
                {
                    let subject = view.read(cx).inspector_subject();
                    let crate::canvas::panels::InspectorSubject::Node { props, .. } = subject
                    else {
                        panic!("expected a node subject, got {subject:?}");
                    };
                    assert!(props.iter().any(|f| f.name == "content"), "got: {props:?}");
                }
                // Render again: the retained inputs are reused, not
                // recreated (a second render must not panic either).
                window.render_frame(cx);
            })
            .unwrap();

            cx.update_window(handle, |_, _, cx| {
                view.update(cx, |v, _| {
                    v.live_hub.take();
                    v.store.take();
                });
            })
            .unwrap();
        }
    }
}
