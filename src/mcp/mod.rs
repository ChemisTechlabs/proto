//! In-process MCP server over the shared embedded store (Phase 4,
//! ChemisTechlabs/proto#5).
//!
//! ## Topology (locked decision)
//!
//! The server runs IN-PROCESS inside the proto app and shares the one
//! embedded SurrealKV connection the canvas uses: [`McpServer::start`] takes
//! the app's existing [`Store`] (`Arc<Store>`) and never opens another one.
//! SurrealKV takes an exclusive lock on the engine directory — even a second
//! open in the same process is rejected (src/storage/mod.rs pins this) — so
//! a separate MCP process could never open the database, and stdio (which
//! implies a separate process) is incoherent here. The transport is
//! therefore **streamable HTTP bound to 127.0.0.1 only**, served at
//! [`MCP_PATH`].
//!
//! An agent write travels the already-proven chain: MCP tool -> the shared
//! store's CRUD layer -> a live-query [`Change`] event -> the canvas live
//! bridge -> targeted repaint (src/canvas/live_bridge.rs). No canvas changes
//! were needed for that path.
//!
//! ## Runtime pattern
//!
//! The HTTP server runs on its **own dedicated tokio runtime** (this module
//! owns it, the same way [`Store`] owns the storage runtime), so the GPUI
//! executor is never involved and never blocked. Every store operation a
//! tool performs is spawned on the **store's** runtime and awaited through
//! the runtime-agnostic `JoinHandle` — the exact pattern
//! src/canvas/live_bridge.rs documents for store work out of the UI
//! executor (see [`handler`]).
//!
//! ## Security
//!
//! - The listener binds `127.0.0.1` only — never `0.0.0.0`, no override.
//! - rmcp's streamable-HTTP config keeps its default loopback-only
//!   `allowed_hosts` (DNS-rebinding protection).
//! - **No authentication in v1** (single-user local topology; any local
//!   process can call the tools). This is an open point for the maintainer:
//!   a multi-user machine or a future non-loopback bind needs an auth story
//!   before those change.
//! - Tool outputs carry project document content only — no secrets, no
//!   paths outside the project data the agent asked for.
//!
//! ## Configuration (environment)
//!
//! - [`ENABLE_ENV`] (`PROTO_MCP`): the GUI app starts the server when the
//!   store opens unless this is exactly `0` ([`enabled_from_env`]).
//! - [`PORT_ENV`] (`PROTO_MCP_PORT`): the listen port; default
//!   [`DEFAULT_PORT`]. `0` requests an ephemeral port (used by the tests);
//!   the bound address is read back through [`McpServer::local_addr`].
//!
//! ## Connecting an external agent
//!
//! The server speaks streamable HTTP MCP at `http://127.0.0.1:<port>/mcp`
//! (default port [`DEFAULT_PORT`]). A client config snippet (Cursor / VS
//! Code / any streamable-HTTP MCP client):
//!
//! ```json
//! {
//!   "mcpServers": {
//!     "proto": {
//!       "url": "http://127.0.0.1:8765/mcp"
//!     }
//!   }
//! }
//! ```
//!
//! Clients that only support stdio can bridge with `mcp-remote`:
//! `npx mcp-remote http://127.0.0.1:8765/mcp`. The tool set is documented in
//! [`handler`]; `tools/list` carries each tool's explicit JSON Schema.

use std::ffi::{OsStr, OsString};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;

use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use tokio::runtime::Runtime;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::storage::Store;

pub mod handler;

/// The URL path the MCP endpoint is served at.
pub const MCP_PATH: &str = "/mcp";

/// The default listen port when [`PORT_ENV`] is unset or unparseable.
pub const DEFAULT_PORT: u16 = 8765;

/// The environment variable disabling the server in the GUI app when set to
/// exactly `0` (`PROTO_MCP=0`).
pub const ENABLE_ENV: &str = "PROTO_MCP";

/// The environment variable overriding the listen port (`PROTO_MCP_PORT`).
pub const PORT_ENV: &str = "PROTO_MCP_PORT";

/// How long [`McpServer::stop`] waits for the serve task before forcing the
/// runtime down — a client holding a stream open must not hang teardown.
const STOP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// Why the MCP server could not start.
#[derive(Debug)]
pub enum McpError {
    /// The loopback listener could not be bound (port in use, permission).
    Bind {
        /// The port that failed.
        port: u16,
        /// The underlying I/O error.
        source: std::io::Error,
    },
    /// The dedicated tokio runtime could not be built.
    Runtime {
        /// The underlying I/O error.
        source: std::io::Error,
    },
}

impl std::fmt::Display for McpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            McpError::Bind { port, source } => {
                write!(
                    f,
                    "cannot bind the MCP listener on 127.0.0.1:{port}: {source}"
                )
            }
            McpError::Runtime { source } => {
                write!(f, "cannot build the MCP runtime: {source}")
            }
        }
    }
}

impl std::error::Error for McpError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            McpError::Bind { source, .. } | McpError::Runtime { source } => Some(source),
        }
    }
}

/// The listen configuration of an [`McpServer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct McpServerConfig {
    /// The port to bind on 127.0.0.1; `0` requests an ephemeral port (the
    /// bound port is read back through [`McpServer::local_addr`]).
    pub port: u16,
}

impl McpServerConfig {
    /// The configuration from the process environment ([`PORT_ENV`]); an
    /// unset or unparseable value falls back to [`DEFAULT_PORT`].
    pub fn from_env() -> Self {
        Self::from_port_env(std::env::var(PORT_ENV).ok())
    }

    /// The pure core of [`McpServerConfig::from_env`], testable without
    /// touching the process environment.
    fn from_port_env(value: Option<String>) -> Self {
        let port = value
            .and_then(|raw| raw.trim().parse::<u16>().ok())
            .unwrap_or(DEFAULT_PORT);
        Self { port }
    }
}

/// Whether the GUI app should start the MCP server, from the process
/// environment: only an explicit `0` in [`ENABLE_ENV`] disables it.
pub fn enabled_from_env() -> bool {
    enabled_from(std::env::var_os(ENABLE_ENV))
}

/// The pure core of [`enabled_from_env`], testable without touching the
/// process environment.
fn enabled_from(value: Option<OsString>) -> bool {
    value.as_deref() != Some(OsStr::new("0"))
}

/// A running in-process MCP server sharing the app's [`Store`].
///
/// Construct with [`McpServer::start`]; the server immediately serves on
/// its own runtime. [`McpServer::stop`] is the deterministic teardown (used
/// by the tests); [`Drop`] is the best-effort path for the GUI app, where
/// the process exit tears everything down anyway.
pub struct McpServer {
    /// The bound loopback address (ephemeral port resolved).
    addr: SocketAddr,
    /// Signals the serve task and every session to shut down.
    cancellation: CancellationToken,
    /// The serve task on the dedicated runtime; `None` once stopped.
    task: Option<JoinHandle<()>>,
    /// The dedicated runtime; `None` once stopped or dropped. An `Option`
    /// for the same reason [`Store`]'s is: dropping a `Runtime` inside an
    /// async context panics, so teardown always goes through
    /// `shutdown_background`.
    runtime: Option<Runtime>,
}

impl McpServer {
    /// Start the server on `127.0.0.1:config.port`, sharing `store` — the
    /// app's existing store, never a second open of the engine directory.
    ///
    /// The listener is bound synchronously so a bind failure surfaces here
    /// (not inside a spawned task) and the bound address — ephemeral port
    /// included — is known when this returns. The HTTP server itself runs
    /// on a dedicated runtime this server owns; store work happens on the
    /// store's runtime (see the module docs).
    pub fn start(store: Arc<Store>, config: McpServerConfig) -> Result<Self, McpError> {
        let bind = |source: std::io::Error| McpError::Bind {
            port: config.port,
            source,
        };
        // Loopback only, always — see the module docs (security).
        let listener =
            std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, config.port)).map_err(bind)?;
        listener.set_nonblocking(true).map_err(bind)?;
        let addr = listener.local_addr().map_err(bind)?;
        let runtime = Runtime::new().map_err(|source| McpError::Runtime { source })?;
        let cancellation = CancellationToken::new();
        let task = runtime.spawn(serve(listener, store, cancellation.clone()));
        Ok(Self {
            addr,
            cancellation,
            task: Some(task),
            runtime: Some(runtime),
        })
    }

    /// The bound loopback address — `http://{addr}{MCP_PATH}` is the endpoint
    /// an external agent connects to.
    pub fn local_addr(&self) -> SocketAddr {
        self.addr
    }

    /// Stop the server: terminate every session, await the serve task
    /// (bounded by [`STOP_TIMEOUT`]), then shut the dedicated runtime down
    /// in the background. Call from a tokio runtime context; the store is
    /// untouched and keeps serving the canvas.
    pub async fn stop(mut self) {
        self.cancellation.cancel();
        if let Some(task) = self.task.take() {
            let _ = tokio::time::timeout(STOP_TIMEOUT, task).await;
        }
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

impl Drop for McpServer {
    /// Best-effort stop: signal the serve task and shut the runtime down
    /// without waiting — dropping a `Runtime` directly panics inside an
    /// async context (the same reasoning as [`Store`]'s `Drop`). Use
    /// [`McpServer::stop`] when teardown must be deterministic.
    fn drop(&mut self) {
        self.cancellation.cancel();
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

/// The serve task: host the rmcp streamable-HTTP tower service on the
/// dedicated runtime. One handler instance per MCP session, all of them
/// sharing the one `store`.
async fn serve(
    listener: std::net::TcpListener,
    store: Arc<Store>,
    cancellation: CancellationToken,
) {
    let result = async {
        let listener = tokio::net::TcpListener::from_std(listener)?;
        let handler = handler::ProtoMcp::new(store);
        let service = StreamableHttpService::new(
            move || Ok(handler.clone()),
            Arc::new(LocalSessionManager::default()),
            StreamableHttpServerConfig::default().with_cancellation_token(cancellation.clone()),
        );
        let router = axum::Router::new().route_service(MCP_PATH, service);
        axum::serve(listener, router)
            .with_graceful_shutdown(cancellation.cancelled_owned())
            .await
    }
    .await;
    if let Err(error) = result {
        // The app has no logging story yet (src/storage/live.rs notes the
        // same); stderr is the only channel a headless run has.
        eprintln!("proto MCP server stopped with an error: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn port_env_overrides_the_default_and_unparseable_values_fall_back() {
        assert_eq!(
            McpServerConfig::from_port_env(Some("1234".to_string())),
            McpServerConfig { port: 1234 }
        );
        assert_eq!(
            McpServerConfig::from_port_env(Some("0".to_string())),
            McpServerConfig { port: 0 },
            "port 0 (ephemeral) passes through for tests"
        );
        assert_eq!(
            McpServerConfig::from_port_env(None),
            McpServerConfig { port: DEFAULT_PORT }
        );
        assert_eq!(
            McpServerConfig::from_port_env(Some("not-a-port".to_string())),
            McpServerConfig { port: DEFAULT_PORT },
            "an unparseable value falls back to the default"
        );
        assert_eq!(
            McpServerConfig::from_port_env(Some(" 42 ".to_string())),
            McpServerConfig { port: 42 },
            "surrounding whitespace is tolerated"
        );
    }

    #[test]
    fn only_an_explicit_zero_disables_the_server() {
        assert!(enabled_from(None), "unset means enabled");
        assert!(enabled_from(Some(OsString::from("1"))));
        assert!(enabled_from(Some(OsString::from("false"))));
        assert!(
            !enabled_from(Some(OsString::from("0"))),
            "only an explicit 0 disables"
        );
    }

    #[test]
    fn the_default_port_is_not_the_ephemeral_range() {
        assert!(DEFAULT_PORT >= 1024, "avoid privileged ports");
    }

    /// The listener binds loopback only, an ephemeral port resolves to a
    /// real one, a second bind of the same port fails at the call site, and
    /// `stop` tears the server down without touching the store.
    #[tokio::test(flavor = "multi_thread")]
    async fn start_binds_loopback_and_stop_tears_down() {
        let dir = tempfile::tempdir().unwrap();
        let store = std::sync::Arc::new(
            crate::storage::Store::open(dir.path())
                .await
                .expect("open store"),
        );

        let server = McpServer::start(store.clone(), McpServerConfig { port: 0 })
            .expect("start on an ephemeral port");
        let addr = server.local_addr();
        assert!(addr.ip().is_loopback(), "loopback only, never 0.0.0.0");
        assert_ne!(addr.port(), 0, "the ephemeral port is resolved");

        // A second server on the same port fails synchronously at start.
        match McpServer::start(store.clone(), McpServerConfig { port: addr.port() }) {
            Err(McpError::Bind { port, .. }) => assert_eq!(port, addr.port()),
            Err(other) => panic!("expected a bind error, got {other:?}"),
            Ok(_) => panic!("a second bind of the same port succeeded"),
        }

        server.stop().await;
        // The store is untouched and still usable after the server stops.
        let projects = store.list_projects().await.expect("store still works");
        assert!(projects.is_empty());
        if let Ok(store) = std::sync::Arc::try_unwrap(store) {
            store.close().await.expect("close store");
        }
    }
}
