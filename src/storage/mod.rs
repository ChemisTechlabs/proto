//! Embedded SurrealDB storage foundation (docs/ir-project.md section 8).
//!
//! Topology: one SurrealKV engine embedded in the app process, one engine
//! directory, one namespace + one database (`chemis`/`proto`) for all
//! projects. The store owns a dedicated tokio runtime — the GPUI canvas is
//! not a tokio app, so the engine's background tasks (session tracking,
//! maintenance) live on a runtime this module controls instead of on
//! whatever runtime a caller happens to use. [`Store::open`] is async and
//! runs the whole bootstrap on that dedicated runtime; the caller only
//! awaits the result, from any runtime.
//!
//! Boot sequence: `DEFINE NAMESPACE`/`DEFINE DATABASE` in Rust bootstrap
//! code (per the `surrealkit.toml` comments), select `chemis`/`proto`, apply
//! `database/schema/` through SurrealKit's `embed_schema!` sync, then read
//! `meta:ddl_version` and write [`DDL_VERSION`] when absent. A stored version
//! that differs from [`DDL_VERSION`] is left untouched — reacting to the
//! mismatch (numbered data migrations) is future work, see docs/ir-project.md
//! section 8.
//!
//! ## Second open of the same directory — observed engine behavior
//!
//! SurrealKV takes an exclusive `flock` on `<dir>/LOCK`, and the lock
//! conflicts **even between two opens in the same process** (flock belongs to
//! the open file description, not the process). Observed on surrealdb 4.1.2 /
//! surrealkv 1.4.0: a second `connect` of the same directory fails with
//! `Database at <dir>/LOCK is already locked by another process` — the
//! wording says "another process", but it fires for same-process second
//! opens too (pinned by the `engine_rejects_a_second_open_itself` test).
//! [`Store::open`] maps that error to [`StorageError::LockHeld`]; the match
//! pins surrealkv's "already locked" wording and degrades to
//! [`StorageError::Connection`] (still surfacing the full message) if a
//! future engine rewords it. Because the lock lives on the filesystem, it
//! also covers two spellings or symlinks of one directory — no
//! process-wide path registry is needed. [`Store::close`] releases the lock
//! deterministically via `Surreal::shutdown` + dropping the last handle.
//!
//! ## Why the client is `Surreal<Any>` and not `Surreal<SurrealKv>`
//!
//! SurrealKit 1.0.0-rc.3's generated `embedded_schema::sync` takes
//! `&Surreal<engine::any::Any>`, and surrealdb 4.1.2 offers no public
//! conversion from `Surreal<SurrealKv>` to `Surreal<Any>`, so the store
//! connects through the `Any` engine with a `surrealkv://` address — the
//! same pattern SurrealKit's own `connect` uses. The engine underneath is
//! still the embedded SurrealKv: same directory, same exclusive lock, same
//! persistence semantics (all verified by the tests below).

use std::fmt;
use std::path::{Path, PathBuf};

use surrealdb::Surreal;
use surrealdb::engine::any::Any;
use tokio::runtime::Runtime;

pub mod crud;
pub mod live;
pub mod mapping;
pub mod paths;

/// The schema DDL version this build writes to `meta:ddl_version` on first
/// open. The code constant is the source of truth — a documented open point
/// in docs/ir-project.md section 8 (code constant vs DDL hash). Bump it
/// whenever `database/schema/*.surql` changes; the migration runner that
/// reacts to a stored-vs-current mismatch is future work.
pub const DDL_VERSION: &str = "1";

// Embeds `database/schema/*.surql` at compile time and generates
// `embedded_schema::sync(&db)`, which applies them to a connected
// `Surreal<Any>` (idempotent; re-running with unchanged content is a no-op).
// The macro's `include_str!` keeps cargo rebuilding this crate when a schema
// file is edited. The generated sync runs with SurrealKit's defaults:
// fail-fast, and prune of entities whose file disappeared from
// `database/schema/`.
surrealkit::embed_schema!();

/// Why a store operation failed. Structured so callers (the canvas, later the
/// MCP host) can react per category; every variant carries the underlying
/// cause.
#[derive(Debug)]
pub enum StorageError {
    /// The dedicated tokio runtime could not be built.
    Runtime {
        /// The underlying I/O error.
        source: std::io::Error,
    },
    /// The engine directory could not be opened — permissions, a corrupt
    /// store, an unsupported path. A directory that is already open reports
    /// [`StorageError::LockHeld`] instead.
    Connection {
        /// The directory that failed to open.
        path: PathBuf,
        /// The engine's error.
        source: surrealdb::Error,
    },
    /// The engine directory is already open, in this process or another one:
    /// the engine's own file lock rejected the open (see the module docs).
    LockHeld {
        /// The directory that is already open.
        path: PathBuf,
        /// The engine's lock error.
        source: surrealdb::Error,
    },
    /// The SurrealKit schema sync failed while applying `database/schema/`.
    Schema {
        /// The sync error (SurrealKit reports through `anyhow`).
        source: surrealkit::anyhow::Error,
    },
    /// An engine request failed: the bootstrap DDL, `use_ns`/`use_db`, the
    /// `meta:ddl_version` read/write, or the engine shutdown in
    /// [`Store::close`].
    Query {
        /// The engine's error.
        source: surrealdb::Error,
    },
    /// The bootstrap task on the dedicated runtime panicked or was cancelled.
    Task {
        /// The join error.
        source: tokio::task::JoinError,
    },
    /// A document↔record mapping or reference-resolution failure (added in
    /// Phase 2 for the CRUD layer): a short id did not resolve through its
    /// unique index, a stored record link dangled, or a stored body failed to
    /// parse back into its IR struct. There is no underlying engine error.
    Data {
        /// What failed and why.
        message: String,
    },
}

impl fmt::Display for StorageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StorageError::Runtime { source } => {
                write!(f, "cannot build the storage runtime: {source}")
            }
            StorageError::Connection { path, source } => {
                write!(f, "cannot open the store at {}: {source}", path.display())
            }
            StorageError::LockHeld { path, .. } => {
                write!(f, "the store at {} is already open", path.display())
            }
            StorageError::Schema { source } => write!(f, "schema sync failed: {source:#}"),
            StorageError::Query { source } => write!(f, "store request failed: {source}"),
            StorageError::Task { source } => write!(f, "storage bootstrap task failed: {source}"),
            StorageError::Data { message } => write!(f, "store data error: {message}"),
        }
    }
}

impl std::error::Error for StorageError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            StorageError::Runtime { source } => Some(source),
            StorageError::Connection { source, .. } => Some(source),
            StorageError::LockHeld { source, .. } => Some(source),
            StorageError::Schema { source } => Some(source.root_cause()),
            StorageError::Query { source } => Some(source),
            StorageError::Task { source } => Some(source),
            StorageError::Data { .. } => None,
        }
    }
}

/// An open embedded store: the client and the dedicated runtime the engine's
/// background tasks live on. Both are `Option` so [`Store::close`] and the
/// `Drop` safety net can take them out piecewise.
pub struct Store {
    /// `None` once [`Store::close`] or the `Drop` safety net took it.
    db: Option<Surreal<Any>>,
    /// `None` once closed or dropped; see the `Drop` impl for why it is an
    /// `Option`.
    runtime: Option<Runtime>,
}

impl Store {
    /// Open the embedded store at `path`, run the bootstrap, and apply the
    /// schema. A second open of the same directory — in this process or
    /// another — fails with [`StorageError::LockHeld`].
    ///
    /// The path must be UTF-8 and must not contain `?` (the engine's endpoint
    /// parsing reads it as a query string and rejects it); `%` is escaped
    /// here so it round-trips through the engine's percent-decoding.
    pub async fn open(path: impl AsRef<Path>) -> Result<Self, StorageError> {
        let path = path.as_ref();
        let runtime = Runtime::new().map_err(|source| StorageError::Runtime { source })?;
        let address = engine_address(path);
        let bootstrap_path = path.to_path_buf();
        // The whole bootstrap runs on the dedicated runtime so the engine's
        // background tasks live there, not on the caller's runtime. Awaiting
        // the join handle works from any runtime.
        let booted = runtime
            .spawn(async move { bootstrap(&bootstrap_path, &address).await })
            .await;
        match booted {
            Ok(Ok(db)) => Ok(Self {
                db: Some(db),
                runtime: Some(runtime),
            }),
            Ok(Err(e)) => {
                // Bootstrap failed: stop the runtime in the background.
                // Dropping it here would panic — this is an async context.
                runtime.shutdown_background();
                Err(e)
            }
            Err(source) => {
                runtime.shutdown_background();
                Err(StorageError::Task { source })
            }
        }
    }

    /// Shut the engine down and release the directory lock so a later `open`
    /// of the same path succeeds. Consumes the store. The runtime is stopped
    /// in the background — dropping a tokio runtime inside an async context
    /// panics, so `close` never drops it directly.
    pub async fn close(mut self) -> Result<(), StorageError> {
        let result = match self.db.take() {
            Some(db) => {
                // Resolves once the datastore is down and no background task
                // holds it; the directory lock is released when the last
                // handle drops (the `Surreal::shutdown` contract).
                let result = db
                    .shutdown()
                    .await
                    .map_err(|source| StorageError::Query { source });
                drop(db);
                result
            }
            None => Ok(()),
        };
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
        result
    }

    /// The connected client. Crate-visible: the CRUD layer (`crud`) runs its
    /// queries through it; the public query surface is the CRUD method set.
    pub(crate) fn db(&self) -> &Surreal<Any> {
        self.db.as_ref().expect("store is open")
    }

    /// The dedicated runtime. Crate-visible: the live-query hub (`live`)
    /// spawns its consumer tasks on it — the engine's background tasks and
    /// the live-notification pump live there, not on the caller's runtime.
    pub(crate) fn runtime(&self) -> &Runtime {
        self.runtime.as_ref().expect("store is open")
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        // Safety net for callers that drop the store without `close`: drop
        // the client first so the engine begins its shutdown, then stop the
        // runtime without waiting — dropping a Runtime inside an async
        // context panics. The engine shutdown then completes on a task nobody
        // awaits, so the lock release is not deterministic on this path;
        // `close` is the graceful path.
        drop(self.db.take());
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

/// The `surrealkv://` address for `path`. The Any engine percent-decodes the
/// path portion, so `%` is escaped here to round-trip; anything else —
/// spaces included — passes through literally (the path never goes through
/// URL parsing). A `?` in the path is rejected by the engine itself.
fn engine_address(path: &Path) -> String {
    let mut address = String::from("surrealkv://");
    for ch in path.to_string_lossy().chars() {
        match ch {
            '%' => address.push_str("%25"),
            _ => address.push(ch),
        }
    }
    address
}

/// Connect and bootstrap: namespace/database DDL, `chemis`/`proto` selection,
/// the SurrealKit schema sync, and the `meta:ddl_version` marker.
async fn bootstrap(path: &Path, address: &str) -> Result<Surreal<Any>, StorageError> {
    let db = surrealdb::engine::any::connect(address)
        .await
        .map_err(|e| classify_open_error(path, e))?;
    let query = |source: surrealdb::Error| StorageError::Query { source };
    db.query("DEFINE NAMESPACE IF NOT EXISTS chemis")
        .await
        .map_err(query)?
        .check()
        .map_err(query)?;
    db.use_ns("chemis").await.map_err(query)?;
    db.query("DEFINE DATABASE IF NOT EXISTS proto")
        .await
        .map_err(query)?
        .check()
        .map_err(query)?;
    db.use_db("proto").await.map_err(query)?;
    embedded_schema::sync(&db)
        .await
        .map_err(|source| StorageError::Schema { source })?;
    if read_ddl_version(&db).await?.is_none() {
        db.query("CREATE meta:ddl_version SET val = $version")
            .bind(serde_json::json!({ "version": DDL_VERSION }))
            .await
            .map_err(query)?
            .check()
            .map_err(query)?;
    }
    Ok(db)
}

/// Map an engine open error to `LockHeld` when it is the directory lock
/// talking, `Connection` otherwise.
fn classify_open_error(path: &Path, source: surrealdb::Error) -> StorageError {
    if is_lock_error(&source) {
        StorageError::LockHeld {
            path: path.to_path_buf(),
            source,
        }
    } else {
        StorageError::Connection {
            path: path.to_path_buf(),
            source,
        }
    }
}

/// Whether an engine open error is the directory lock. Matches surrealkv
/// 1.4.0's wording (`... is already locked by another process`, surfaced
/// through the SDK as "There was a problem with the datastore: Other error:
/// Database at <dir>/LOCK is already locked by another process"); a reworded
/// future engine degrades to `Connection`, which still surfaces the message.
fn is_lock_error(err: &surrealdb::Error) -> bool {
    format!("{err} {err:?}")
        .to_lowercase()
        .contains("already locked")
}

/// The stored `meta:ddl_version`, or `None` when the marker is absent.
async fn read_ddl_version(db: &Surreal<Any>) -> Result<Option<String>, StorageError> {
    let query = |source: surrealdb::Error| StorageError::Query { source };
    let mut res = db
        .query("SELECT VALUE val FROM meta:ddl_version")
        .await
        .map_err(query)?
        .check()
        .map_err(query)?;
    let vals: Vec<serde_json::Value> = res.take(0).map_err(query)?;
    Ok(vals.first().and_then(|v| v.as_str()).map(str::to_owned))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A project row satisfying every non-optional field of project.surql
    /// (schema_version, name, title, author, created, updated are
    /// `TYPE string`; defaults is `TYPE object`; boards has DEFAULT []).
    fn insert_project(name: &str) -> String {
        format!(
            "INSERT INTO project {{
                schema_version: '1.0.0',
                name: '{name}',
                title: 'Demo',
                author: 'test',
                created: '2026-12-21',
                updated: '2026-12-21',
                defaults: {{ theme: 'brand', mode: 'light' }}
            }};"
        )
    }

    /// The stored `meta:ddl_version` value, read with an independent query
    /// (not the bootstrap helper).
    async fn stored_ddl_version(db: &Surreal<Any>) -> Option<String> {
        let mut res = db
            .query("SELECT VALUE val FROM meta:ddl_version")
            .await
            .expect("select meta:ddl_version")
            .check()
            .expect("check select");
        let vals: Vec<serde_json::Value> = res.take(0).expect("take ddl_version rows");
        vals.first().and_then(|v| v.as_str()).map(str::to_owned)
    }

    /// Schema applies cleanly on a fresh embedded engine in a unique temp
    /// directory: open succeeds, and the schema verifiably landed — the
    /// unique index from project.surql rejects a duplicate `name` (a
    /// black-box probe; no INFO parsing).
    #[tokio::test(flavor = "multi_thread")]
    async fn schema_applies_cleanly_on_a_fresh_engine() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path())
            .await
            .expect("open on a fresh directory");
        let db = store.db();

        db.query(&insert_project("demo"))
            .await
            .expect("first insert awaits")
            .check()
            .expect("first insert applies");
        let duplicate = db
            .query(&insert_project("demo"))
            .await
            .expect("second insert awaits")
            .check();
        assert!(
            duplicate.is_err(),
            "project_name_unique did not reject a duplicate name — schema not applied?"
        );

        store.close().await.expect("close");
    }

    /// Data persists across restarts: open, INSERT one project row, close,
    /// reopen the same path, SELECT the row back and assert it matches.
    #[tokio::test(flavor = "multi_thread")]
    async fn data_persists_across_restarts() {
        let dir = tempfile::tempdir().unwrap();

        let store = Store::open(dir.path()).await.expect("first open");
        store
            .db()
            .query(&insert_project("demo"))
            .await
            .expect("insert awaits")
            .check()
            .expect("insert applies");
        store.close().await.expect("close releases the lock");

        let store = Store::open(dir.path()).await.expect("reopen after close");
        let mut res = store
            .db()
            .query("SELECT name, title, author, schema_version, created, updated, defaults FROM project;")
            .await
            .expect("select awaits")
            .check()
            .expect("select applies");
        let rows: Vec<serde_json::Value> = res.take(0).expect("take rows");
        assert_eq!(rows.len(), 1, "expected exactly the inserted row: {rows:?}");
        let row = &rows[0];
        assert_eq!(row["name"], "demo");
        assert_eq!(row["title"], "Demo");
        assert_eq!(row["author"], "test");
        assert_eq!(row["schema_version"], "1.0.0");
        assert_eq!(row["created"], "2026-12-21");
        assert_eq!(row["updated"], "2026-12-21");
        assert_eq!(row["defaults"]["theme"], "brand");
        assert_eq!(row["defaults"]["mode"], "light");

        store.close().await.expect("close");
    }

    /// A second open of the same path is rejected with `LockHeld`, and
    /// `close` releases the directory so a later open succeeds.
    #[tokio::test(flavor = "multi_thread")]
    async fn second_open_of_the_same_path_is_lock_held() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).await.expect("first open");

        let second = Store::open(dir.path()).await;
        match second {
            Err(StorageError::LockHeld { path, .. }) => {
                assert_eq!(path, dir.path(), "LockHeld carries the directory");
            }
            Err(other) => panic!("expected LockHeld, got {other:?}"),
            Ok(_) => panic!("second open of the same path succeeded"),
        }

        store.close().await.expect("close releases the lock");
        let reopened = Store::open(dir.path()).await.expect("reopen after close");
        reopened.close().await.expect("close");
    }

    /// `meta:ddl_version` is written on first open and reads back on reopen.
    #[tokio::test(flavor = "multi_thread")]
    async fn ddl_version_is_written_on_first_open_and_reads_back_on_reopen() {
        let dir = tempfile::tempdir().unwrap();

        let store = Store::open(dir.path()).await.expect("first open");
        assert_eq!(
            stored_ddl_version(store.db()).await.as_deref(),
            Some(DDL_VERSION),
            "first open writes the marker"
        );
        store.close().await.expect("close");

        let store = Store::open(dir.path()).await.expect("reopen");
        assert_eq!(
            stored_ddl_version(store.db()).await.as_deref(),
            Some(DDL_VERSION),
            "reopen reads the marker back"
        );
        store.close().await.expect("close");
    }

    /// Pins the observed engine behavior documented in the module docs: the
    /// engine itself rejects a second open of the same directory, even in
    /// one process (surrealdb 4.1.2 / surrealkv 1.4.0). Re-verify on engine
    /// upgrades; `Store::open`'s LockHeld mapping depends on it.
    #[tokio::test(flavor = "multi_thread")]
    async fn engine_rejects_a_second_open_itself() {
        let dir = tempfile::tempdir().unwrap();
        let address = engine_address(dir.path());
        let first = surrealdb::engine::any::connect(address.as_str())
            .await
            .expect("first raw connect");
        let second = surrealdb::engine::any::connect(address.as_str()).await;
        match second {
            Err(e) => assert!(
                is_lock_error(&e),
                "second raw connect failed, but not with the lock wording: {e}"
            ),
            Ok(_) => panic!("engine allowed a second open of the same directory"),
        }
        drop(first);
    }
}
