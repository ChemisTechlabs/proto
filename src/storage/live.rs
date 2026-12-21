//! Live-query hub: store changes observed as they commit (docs/ir-project.md
//! section 8).
//!
//! This is the observation half of the maintainer requirement "Data should be
//! observed directly from surrealdb in live queries. After any change, repaint
//! specific canvas component." The canvas repaint wiring is the follow-up
//! task; this module only turns engine notifications into a subscribable event
//! stream.
//!
//! ## Shape
//!
//! One `LIVE SELECT * FROM <table>` per observed table ([`OBSERVABLE_TABLES`]),
//! started on the first [`LiveHub::subscribe`] of that table. Every
//! notification the engine delivers is converted to a [`Change`] and
//! rebroadcast through a `tokio::sync::broadcast` channel, so any number of
//! subscribers (the canvas, later the MCP host) each receive every event. A
//! second `subscribe` of the same table adds a receiver to the same channel
//! instead of starting a second live query.
//!
//! ## Runtime pattern
//!
//! The same split as [`crate::storage::crud`]: engine requests are awaited on
//! the caller's runtime — `subscribe` awaits the `LIVE SELECT` there, like
//! every CRUD operation — while the long-running consumer task is spawned on
//! the store's dedicated runtime ([`Store::runtime`]), next to the engine's
//! own background tasks and the live-notification pump. The notification
//! stream crosses from one runtime to the other exactly once, at spawn: it
//! wraps an `async_channel::Receiver`, which is runtime-agnostic. The one
//! runtime-sensitive operation — dropping the stream, which makes the SDK
//! spawn the `KILL` (below) — always happens inside the consumer task, on the
//! store's runtime. No `block_on`, no nested runtime.
//!
//! ## Notifications and record ids (surrealdb 4.1.2)
//!
//! `db.select(..).live().await` runs a real `LIVE SELECT` statement, reads the
//! query uuid it returns, and registers a notification channel for it
//! (surrealdb-4.1.2 `src/method/live.rs`). Each notification carries
//! `query_id`, `action` ([`Action`] — Create/Update/Delete, plus Killed and
//! Error) and `data`: the record image, which is the after image for
//! Create/Update and the before image for Delete, both carrying the record id
//! in their `id` field (surrealdb-core-4.1.2
//! `src/exec/operators/write/stages/lives.rs`, `with_record_id`). The SDK does
//! not pass the core notification's dedicated record-id field through to
//! `Notification`, so [`Change::record_id`] is read from `data.id`, in the
//! same SQL string form (`table:key`) the CRUD layer uses everywhere.
//!
//! ## Kill semantics (surrealdb 4.1.2)
//!
//! Dropping the notification stream kills the live query: the SDK's `Drop for
//! Stream` spawns a task that runs the engine's kill, which removes the
//! session's registration and runs the SQL `KILL` statement
//! (surrealdb-4.1.2 `src/method/live.rs`; surrealdb-engine-local-4.1.2
//! `src/engine.rs`). The kill is fire-and-forget — a failure is logged by the
//! SDK, not returned — and the `tokio::spawn` inside it needs a runtime
//! context, which is why the stream is only ever dropped inside the consumer
//! task. A `Killed` notification ends the stream instead of yielding an item,
//! so a stream that saw its own kill is not killed twice.
//! [`LiveHub::unsubscribe`] and [`LiveHub::close`] signal the consumer task,
//! await its exit (the stream is dropped there) and then drop the broadcast
//! senders, so the channel is closed when they return. [`Drop`] is the
//! best-effort path: it signals every task but cannot await them.
//!
//! ## Lifecycle ordering
//!
//! Close or drop the hub **before** [`Store::close`]: the consumer tasks run
//! on the store's runtime and hold session handles, and a kill that races the
//! engine shutdown cannot run. `close` is the deterministic teardown.
//!
//! ## Open points
//!
//! - The app has no logging story yet: notifications that carry no record
//!   (the `Error` action) or arrive as an engine error are skipped silently.
//! - A receiver that falls behind the broadcast capacity misses events
//!   (`RecvError::Lagged`); events are change hints, not state — a lagging
//!   subscriber re-reads what it needs from the store.
//! - On the best-effort [`Drop`] path the engine-side kill can race the
//!   session teardown; use [`LiveHub::close`] when the live query must be
//!   gone from the datastore (pinned by the tests below).

use std::collections::HashMap;
use std::sync::{Arc, Mutex as StdMutex};

use futures::StreamExt;
use surrealdb::engine::any::Any;
use surrealdb::opt::Resource;
use surrealdb::types::{Action, ToSql, Uuid, Value as Sv};
use surrealdb::{Notification, Stream, Surreal};
use tokio::runtime::Handle;
use tokio::sync::{Mutex, broadcast, oneshot};
use tokio::task::JoinHandle;

use super::{StorageError, Store};

/// The tables a subscription can observe: the document tables, the `places`
/// relation table and the `asset` registry (docs/ir-project.md section 8).
/// `meta`, `revision` and `user` are deliberately absent — store state and
/// history, not live document content.
pub const OBSERVABLE_TABLES: [&str; 8] = [
    "project",
    "board",
    "frame",
    "theme",
    "component",
    "design_system",
    "places",
    "asset",
];

/// Per-table broadcast capacity. A receiver that falls this far behind gets
/// `RecvError::Lagged` and re-reads state from the store (see the module
/// docs); 256 events is far beyond what a canvas repaint burst produces.
const CHANNEL_CAPACITY: usize = 256;

/// What happened to a record. Maps the engine's `Create`/`Update`/`Delete`
/// actions; the engine's `Killed` and `Error` actions never become events
/// (see [`to_change`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeAction {
    /// The record was created.
    Create,
    /// The record was updated.
    Update,
    /// The record was deleted.
    Delete,
}

/// One observed change, rebroadcast to every subscriber of the table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// The observed table (one of [`OBSERVABLE_TABLES`]).
    pub table: &'static str,
    /// The record id in its SQL string form (`table:key`) — the same form
    /// the CRUD layer reads and writes.
    pub record_id: String,
    /// What happened to the record.
    pub action: ChangeAction,
}

/// One table's live query and its fan-out state.
struct Subscription {
    /// The hub's handle on the broadcast channel; the consumer task holds a
    /// clone. Both must be gone for the channel to close.
    tx: broadcast::Sender<Change>,
    /// Signals the consumer task to stop and drop its stream (the kill).
    stop: oneshot::Sender<()>,
    /// The consumer task on the store's runtime.
    task: JoinHandle<()>,
    /// The live query's uuid, captured from the first notification (the SDK
    /// exposes it on `Notification`, not on the stream). `None` until the
    /// first event arrives.
    query_id: Arc<StdMutex<Option<Uuid>>>,
}

/// The live-query hub over an open [`Store`].
///
/// Holds its own client handle (a clone of the store's, hence its own
/// engine session) and a handle on the store's runtime. Construct with
/// [`LiveHub::new`]; tear down with [`LiveHub::close`] before
/// [`Store::close`] (see the module docs).
pub struct LiveHub {
    /// The hub's own session handle; every `LIVE SELECT` it starts registers
    /// under this session.
    db: Surreal<Any>,
    /// The store's runtime, where the consumer tasks are spawned.
    runtime: Handle,
    /// One subscription per observed table.
    subscriptions: Mutex<HashMap<&'static str, Subscription>>,
}

impl LiveHub {
    /// Build a hub over an open store. Sync: cloning the client handle and
    /// the runtime handle starts no engine request.
    pub fn new(store: &Store) -> Self {
        Self {
            db: store.db().clone(),
            runtime: store.runtime().handle().clone(),
            subscriptions: Mutex::new(HashMap::new()),
        }
    }

    /// Subscribe to changes on `table`, starting its `LIVE SELECT` on first
    /// use. Returns a broadcast receiver that gets every [`Change`] on the
    /// table; subscribing the same table again returns another receiver on
    /// the same channel (one live query per table).
    ///
    /// The `LIVE SELECT` is awaited on the caller's runtime, like every CRUD
    /// operation; only the consumer task runs on the store's runtime. The
    /// subscription map lock is held across that await so two concurrent
    /// subscribes of one table cannot start two live queries.
    ///
    /// Fails with [`StorageError::Data`] when `table` is not one of
    /// [`OBSERVABLE_TABLES`], and with [`StorageError::Query`] when the
    /// engine rejects the `LIVE SELECT`.
    pub async fn subscribe(
        &self,
        table: &'static str,
    ) -> Result<broadcast::Receiver<Change>, StorageError> {
        if !OBSERVABLE_TABLES.contains(&table) {
            return Err(StorageError::Data {
                message: format!("cannot observe table `{table}`: not one of OBSERVABLE_TABLES"),
            });
        }
        let mut subscriptions = self.subscriptions.lock().await;
        if let Some(existing) = subscriptions.get(table) {
            return Ok(existing.tx.subscribe());
        }
        let stream: Stream<Sv> = self
            .db
            .select(Resource::Table(table.into()))
            .live()
            .await
            .map_err(|source| StorageError::Query { source })?;
        let (tx, rx) = broadcast::channel(CHANNEL_CAPACITY);
        let (stop_tx, stop_rx) = oneshot::channel();
        let query_id = Arc::new(StdMutex::new(None));
        let task = self.runtime.spawn(consume(
            table,
            stream,
            tx.clone(),
            stop_rx,
            Arc::clone(&query_id),
        ));
        subscriptions.insert(
            table,
            Subscription {
                tx,
                stop: stop_tx,
                task,
                query_id,
            },
        );
        Ok(rx)
    }

    /// End the subscription on `table`: signal the consumer task, await its
    /// exit (it drops the notification stream there, which kills the live
    /// query — see the module docs) and drop the broadcast senders, so the
    /// channel is closed when this returns. Idempotent: a table with no
    /// subscription is a no-op.
    ///
    /// The engine-side kill itself is fire-and-forget in the SDK (a spawned
    /// task); it has been *started* when this returns, not necessarily
    /// *committed* — poll the datastore if a caller must know (the
    /// `unsubscribe_closes_the_channel_and_kills_the_live_query` test shows
    /// how).
    pub async fn unsubscribe(&self, table: &str) -> Result<(), StorageError> {
        let removed = {
            let mut subscriptions = self.subscriptions.lock().await;
            subscriptions.remove(table)
        };
        let Some(sub) = removed else {
            return Ok(());
        };
        // The lock is released before awaiting the task so a concurrent
        // subscribe of the same table can start a fresh live query while
        // this one winds down.
        let Subscription {
            tx,
            stop,
            task,
            query_id: _,
        } = sub;
        let _ = stop.send(());
        task.await.map_err(|source| StorageError::Task { source })?;
        // The task's sender clone dropped with it; dropping the hub's handle
        // closes the channel for every receiver.
        drop(tx);
        Ok(())
    }

    /// The live query uuid of `table`'s subscription, once the first
    /// notification has named it (`None` before that or when the table is not
    /// subscribed). Diagnostics and tests use it to address the query
    /// directly (e.g. a `KILL` probe); the canvas should not need it.
    pub async fn query_id(&self, table: &str) -> Option<Uuid> {
        let subscriptions = self.subscriptions.lock().await;
        subscriptions
            .get(table)
            .and_then(|sub| *sub.query_id.lock().expect("query_id lock poisoned"))
    }

    /// End every subscription and await every consumer task. Consumes the
    /// hub; the deterministic teardown to run before [`Store::close`].
    pub async fn close(self) -> Result<(), StorageError> {
        let drained: Vec<Subscription> = {
            let mut subscriptions = self.subscriptions.lock().await;
            subscriptions.drain().map(|(_, sub)| sub).collect()
        };
        let mut first_error = None;
        for sub in drained {
            let _ = sub.stop.send(());
            if let Err(source) = sub.task.await
                && first_error.is_none()
            {
                first_error = Some(StorageError::Task { source });
            }
        }
        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }
}

impl Drop for LiveHub {
    /// Best-effort stop: signal every consumer task and detach them. The
    /// tasks drop their streams on the store's runtime, which starts the
    /// kills, but nothing here awaits them — and the engine-side kill can
    /// race the session teardown that dropping the hub's client handle
    /// triggers. Use [`LiveHub::close`] when teardown must be deterministic
    /// (see the module docs).
    fn drop(&mut self) {
        for (_, sub) in self.subscriptions.get_mut().drain() {
            let _ = sub.stop.send(());
        }
    }
}

/// The consumer task: rebroadcast every notification on `stream` as a
/// [`Change`] until the stream ends or `stop` fires, then drop the stream —
/// inside this task, on the store's runtime, which is what kills the live
/// query (the SDK's drop-kill spawns and needs a runtime context).
async fn consume(
    table: &'static str,
    mut stream: Stream<Sv>,
    tx: broadcast::Sender<Change>,
    mut stop: oneshot::Receiver<()>,
    query_id: Arc<StdMutex<Option<Uuid>>>,
) {
    loop {
        tokio::select! {
            _ = &mut stop => break,
            item = stream.next() => {
                let Some(item) = item else {
                    // The stream ended: the live query was killed (its own or
                    // the engine's teardown). Nothing left to consume.
                    break;
                };
                match item {
                    Ok(notification) => {
                        *query_id.lock().expect("query_id lock poisoned") =
                            Some(notification.query_id);
                        if let Some(change) = to_change(table, &notification) {
                            // A send to a channel with no receivers, or to
                            // lagging ones, loses nothing the store does not
                            // still hold: events are hints, not state.
                            let _ = tx.send(change);
                        }
                    }
                    Err(_) => {
                        // An engine error delivered on the notification
                        // channel. Skipped silently for now — the app has no
                        // logging story yet (see the module docs).
                    }
                }
            }
        }
    }
    drop(stream);
}

/// Map an engine notification to a [`Change`], or `None` when it carries no
/// record change. `Killed` never reaches here (the SDK ends the stream on it
/// instead of yielding an item) and `Error` carries a message, not a record.
fn to_change(table: &'static str, notification: &Notification<Sv>) -> Option<Change> {
    let action = match notification.action {
        Action::Create => ChangeAction::Create,
        Action::Update => ChangeAction::Update,
        Action::Delete => ChangeAction::Delete,
        Action::Killed | Action::Error => return None,
    };
    // The data is the record image — the after image for Create/Update, the
    // before image for Delete — and both carry the record id in `id`.
    let Sv::Object(body) = &notification.data else {
        return None;
    };
    let Some(Sv::RecordId(rid)) = body.get("id") else {
        return None;
    };
    Some(Change {
        table,
        record_id: rid.to_sql(),
        action,
    })
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::sync::broadcast::error::RecvError;

    use super::*;

    /// Positive assertions wait this long for an event; delivery is
    /// in-process but crosses several tasks (write -> pump -> consumer).
    const WAIT: Duration = Duration::from_secs(5);
    /// Negative assertions (no event may arrive) wait this long. The engine's
    /// own kill test uses 500ms for the same pattern.
    const SILENCE: Duration = Duration::from_millis(500);

    /// Run a raw statement through the store, asserting it applies.
    async fn run(store: &Store, sql: &str) {
        store
            .db()
            .query(sql)
            .await
            .expect("query awaits")
            .check()
            .expect("query applies");
    }

    /// A project and a theme with deterministic record ids, so frame writes
    /// satisfy their `ASSERT record::exists` links (frame.surql).
    async fn seed_project_and_theme(store: &Store) {
        run(
            store,
            "CREATE project:demo CONTENT {
                schema_version: '1.0.0',
                name: 'demo',
                title: 'Demo',
                author: 'test',
                created: '2026-12-21',
                updated: '2026-12-21',
                defaults: { theme: 'brand', mode: 'light' }
            }",
        )
        .await;
        run(
            store,
            "CREATE theme:brandlight CONTENT { name: 'brand', mode: 'light', project: project:demo }",
        )
        .await;
    }

    /// One frame write = one statement = one expected notification.
    async fn create_frame(store: &Store, id: &str) {
        run(
            store,
            &format!(
                "CREATE frame:{id} CONTENT {{
                    name: '{id}',
                    project: project:demo,
                    theme: theme:brandlight,
                    viewport: {{ preset: 'desktop' }},
                    root: {{ id: 'root' }}
                }}"
            ),
        )
        .await;
    }

    /// The next event on the channel, within [`WAIT`].
    async fn next_change(rx: &mut broadcast::Receiver<Change>) -> Change {
        tokio::time::timeout(WAIT, rx.recv())
            .await
            .expect("timed out waiting for a change event")
            .expect("the channel closed while a change was expected")
    }

    /// Assert no event arrives within `wait` while the subscription must
    /// still be live.
    async fn assert_silence(rx: &mut broadcast::Receiver<Change>, wait: Duration) {
        match tokio::time::timeout(wait, rx.recv()).await {
            Err(_) => {}
            Ok(Ok(change)) => panic!("unexpected change event: {change:?}"),
            Ok(Err(error)) => panic!("expected a live channel, got {error:?}"),
        }
    }

    /// Drain the channel until it closes (events broadcast before a stop are
    /// legitimately still buffered), within [`WAIT`].
    async fn assert_closed(rx: &mut broadcast::Receiver<Change>) {
        let closed = tokio::time::timeout(WAIT, async {
            loop {
                match rx.recv().await {
                    Err(RecvError::Closed) => break,
                    Ok(_) | Err(RecvError::Lagged(_)) => continue,
                }
            }
        })
        .await;
        assert!(closed.is_ok(), "the channel never closed");
    }

    /// Create, update and delete on an observed table each rebroadcast as one
    /// event carrying the table, the record id and the action.
    #[tokio::test(flavor = "multi_thread")]
    async fn create_update_delete_rebroadcast_as_events() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).await.expect("open");
        seed_project_and_theme(&store).await;
        let hub = LiveHub::new(&store);
        let mut rx = hub.subscribe("frame").await.expect("subscribe frame");

        create_frame(&store, "f1").await;
        let change = next_change(&mut rx).await;
        assert_eq!(change.table, "frame");
        assert_eq!(change.record_id, "frame:f1");
        assert_eq!(change.action, ChangeAction::Create);

        run(&store, "UPDATE frame:f1 SET title = 'Renamed'").await;
        let change = next_change(&mut rx).await;
        assert_eq!(change.table, "frame");
        assert_eq!(change.record_id, "frame:f1");
        assert_eq!(change.action, ChangeAction::Update);

        run(&store, "DELETE frame:f1").await;
        let change = next_change(&mut rx).await;
        assert_eq!(change.table, "frame");
        assert_eq!(change.record_id, "frame:f1");
        assert_eq!(change.action, ChangeAction::Delete);

        hub.close().await.expect("close hub");
        store.close().await.expect("close store");
    }

    /// A change on an unrelated table does not arrive on the frame
    /// subscription. The positive control at the end proves the subscription
    /// was live during the silence window — without it, the silence would
    /// prove nothing.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_change_on_an_unrelated_table_does_not_arrive() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).await.expect("open");
        seed_project_and_theme(&store).await;
        let hub = LiveHub::new(&store);
        let mut rx = hub.subscribe("frame").await.expect("subscribe frame");

        run(
            &store,
            "CREATE board:b1 CONTENT { name: 'b1', parent: project:demo }",
        )
        .await;
        assert_silence(&mut rx, SILENCE).await;

        create_frame(&store, "f1").await;
        let change = next_change(&mut rx).await;
        assert_eq!(change.record_id, "frame:f1");
        assert_eq!(change.action, ChangeAction::Create);

        hub.close().await.expect("close hub");
        store.close().await.expect("close store");
    }

    /// Two subscribers on the same table both receive every event — one live
    /// query, fanned out through the broadcast channel.
    #[tokio::test(flavor = "multi_thread")]
    async fn two_subscribers_on_the_same_table_both_receive() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).await.expect("open");
        seed_project_and_theme(&store).await;
        let hub = LiveHub::new(&store);
        let mut rx1 = hub.subscribe("frame").await.expect("first subscribe");
        let mut rx2 = hub.subscribe("frame").await.expect("second subscribe");

        create_frame(&store, "f1").await;
        let first = next_change(&mut rx1).await;
        let second = next_change(&mut rx2).await;
        assert_eq!(first, second, "both receivers get the same event");
        assert_eq!(first.record_id, "frame:f1");
        assert_eq!(first.action, ChangeAction::Create);
        assert!(
            hub.query_id("frame").await.is_some(),
            "the first event named the live query"
        );

        hub.close().await.expect("close hub");
        store.close().await.expect("close store");
    }

    /// After `unsubscribe`: no further events arrive, the channel is closed,
    /// and the live query is gone from the datastore.
    #[tokio::test(flavor = "multi_thread")]
    async fn unsubscribe_closes_the_channel_and_kills_the_live_query() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).await.expect("open");
        seed_project_and_theme(&store).await;
        let hub = LiveHub::new(&store);
        let mut rx = hub.subscribe("frame").await.expect("subscribe frame");

        // PROOF THE SUBSCRIPTION IS LIVE: without an event before the
        // unsubscribe, the absence of events after it would prove nothing.
        create_frame(&store, "f1").await;
        let change = next_change(&mut rx).await;
        assert_eq!(change.action, ChangeAction::Create);
        let qid = hub
            .query_id("frame")
            .await
            .expect("the first event named the live query");

        hub.unsubscribe("frame").await.expect("unsubscribe");
        assert_closed(&mut rx).await;
        assert!(
            hub.query_id("frame").await.is_none(),
            "the subscription is gone from the hub"
        );

        // A later write produces no event: the channel is closed, so recv
        // answers Closed immediately rather than hanging.
        create_frame(&store, "f2").await;
        match rx.recv().await {
            Err(RecvError::Closed) => {}
            Ok(change) => panic!("event arrived after unsubscribe: {change:?}"),
            Err(error) => panic!("unexpected recv error: {error:?}"),
        }

        // Engine side: the live query is gone from the datastore. The SDK
        // kills it on stream drop through a spawned task (fire-and-forget),
        // so poll — a KILL of a subscription the node no longer holds fails
        // (surrealdb-core-4.1.2 src/exec/kill.rs), and that failure is the
        // proof. The probe itself may be the kill that lands; either way the
        // loop ends only once a KILL fails, i.e. the subscription is gone.
        let probe = async {
            loop {
                let killed = store
                    .db()
                    .query(format!("KILL {}", qid.to_sql()))
                    .await
                    .expect("kill probe awaits")
                    .check();
                if killed.is_err() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        tokio::time::timeout(WAIT, probe)
            .await
            .expect("the live query was still in the datastore after unsubscribe");

        store.close().await.expect("close store");
    }

    /// Dropping the hub (without `close`) stops the subscriptions: no further
    /// events arrive. The engine-side kill on this path is best-effort (see
    /// the module docs), so only the hub-level contract is asserted here.
    #[tokio::test(flavor = "multi_thread")]
    async fn dropping_the_hub_stops_the_subscriptions() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).await.expect("open");
        seed_project_and_theme(&store).await;
        let hub = LiveHub::new(&store);
        let mut rx = hub.subscribe("frame").await.expect("subscribe frame");

        create_frame(&store, "f1").await;
        next_change(&mut rx).await;

        drop(hub);
        assert_closed(&mut rx).await;

        create_frame(&store, "f2").await;
        match rx.recv().await {
            Err(RecvError::Closed) => {}
            Ok(change) => panic!("event arrived after the hub was dropped: {change:?}"),
            Err(error) => panic!("unexpected recv error: {error:?}"),
        }

        store.close().await.expect("close store");
    }

    /// Tables outside [`OBSERVABLE_TABLES`] are rejected, and every observable
    /// table accepts a `LIVE SELECT` on the embedded engine.
    #[tokio::test(flavor = "multi_thread")]
    async fn only_observable_tables_subscribe() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).await.expect("open");
        let hub = LiveHub::new(&store);

        for table in ["meta", "revision", "user"] {
            match hub.subscribe(table).await {
                Err(StorageError::Data { .. }) => {}
                Err(other) => panic!("expected a Data error for `{table}`, got {other:?}"),
                Ok(_) => panic!("subscribing to `{table}` succeeded"),
            }
        }

        for table in OBSERVABLE_TABLES {
            hub.subscribe(table)
                .await
                .unwrap_or_else(|e| panic!("subscribing to `{table}` failed: {e}"));
        }

        hub.close().await.expect("close hub");
        store.close().await.expect("close store");
    }
}
