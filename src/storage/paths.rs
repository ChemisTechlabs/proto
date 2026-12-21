//! Store directory resolution, shared by the canvas app
//! (`src/canvas/live_bridge.rs`) and the CLI (`src/main.rs`) so both always
//! read the same embedded store. Resolution order: the [`STORE_ENV`]
//! environment variable overrides everything; otherwise the platform
//! app-data directory (`<data>/proto/proto-db`); otherwise the relative
//! `./data/proto-db` — the same relative path `surrealkit.toml`'s `local`
//! target uses, so the SurrealKit CLI and the app agree on the location.
//!
//! The engine takes an exclusive lock on the directory, so exactly one
//! process opens it at a time: while the canvas app runs, CLI store commands
//! fail with `StorageError::LockHeld`.

use std::path::PathBuf;

/// The environment variable overriding the store directory. Used by tests
/// and dev runs to point the app and the CLI at a scratch store.
pub const STORE_ENV: &str = "PROTO_CANVAS_DB";

/// The store directory: [`STORE_ENV`] when set, else the platform app-data
/// directory (`<data>/proto/proto-db`), else `./data/proto-db`.
pub fn default_store_path() -> PathBuf {
    store_path_from(
        std::env::var_os(STORE_ENV).map(PathBuf::from),
        platform_data_dir(),
    )
}

/// The pure core of [`default_store_path`], testable without touching the
/// process environment.
fn store_path_from(env_override: Option<PathBuf>, platform_data: Option<PathBuf>) -> PathBuf {
    env_override
        .or_else(|| platform_data.map(|dir| dir.join("proto").join("proto-db")))
        .unwrap_or_else(|| PathBuf::from("./data/proto-db"))
}

/// The platform app-data directory, when the conventional environment
/// variables are present.
#[cfg(target_os = "macos")]
fn platform_data_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|home| PathBuf::from(home).join("Library/Application Support"))
}

/// The platform app-data directory, when the conventional environment
/// variables are present.
#[cfg(target_os = "windows")]
fn platform_data_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(PathBuf::from)
}

/// The platform app-data directory, when the conventional environment
/// variables are present.
#[cfg(all(unix, not(target_os = "macos")))]
fn platform_data_dir() -> Option<PathBuf> {
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn store_path_prefers_the_env_override() {
        assert_eq!(
            store_path_from(
                Some(PathBuf::from("/tmp/scratch-db")),
                Some(PathBuf::from("/data"))
            ),
            PathBuf::from("/tmp/scratch-db")
        );
    }

    #[test]
    fn store_path_uses_the_platform_data_dir_then_the_relative_default() {
        assert_eq!(
            store_path_from(None, Some(PathBuf::from("/data"))),
            PathBuf::from("/data/proto/proto-db")
        );
        assert_eq!(
            store_path_from(None, None),
            PathBuf::from("./data/proto-db"),
            "the fallback matches surrealkit.toml's local target"
        );
    }
}
