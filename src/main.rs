//! Smoke CLI + canvas app: parse one JSON document and report kind + id,
//! export or check the combined IR JSON Schema, load and validate a whole
//! project directory, read the embedded store the canvas app uses, or — with
//! no arguments — open the canvas app itself.
//!
//! - `proto` (no args) — open the canvas app window. Requires the `gui`
//!   feature (in the default feature set); a `--no-default-features` build
//!   prints an error and exits with failure instead.
//! - `proto <document.json>` — parse and describe one document.
//! - `proto schema [path]` — print the combined schema, or write it to `path`
//!   (the committed artifact is `schemas/ir.schema.json`).
//! - `proto schema --check` — compare the committed `schemas/ir.schema.json`
//!   against the generated one (semantic JSON comparison); for CI.
//! - `proto validate <project-dir>` — load the project directory and print
//!   every validation finding; exit 0 when no Error-severity finding exists,
//!   1 otherwise, 2 on load errors.
//! - `proto validate --db <project-name>` — the same validation, but loading
//!   the project from the embedded store instead of the filesystem; same
//!   finding format and exit codes (2 on load/store errors, including an
//!   unknown project name).
//! - `proto projects` — list the projects in the embedded store (name and
//!   title); exit 0 on success, 2 on store errors.
//!
//! The store commands read the same embedded SurrealKV store as the
//! canvas app, at the shared resolved path (`src/storage/paths.rs`:
//! `PROTO_CANVAS_DB` override, platform app-data directory, `./data/proto-db`
//! fallback). The engine takes an exclusive lock on the store directory, so
//! while the app (or another process) has the store open these commands fail
//! with a clear "already open" error — close the app first.

use proto::storage::crud::ProjectEntry;
use proto::storage::paths::default_store_path;
use proto::{Document, IrError, Severity, StorageError, Store, schema, validate_workspace};
use std::path::Path;
use std::process::ExitCode;

// GUI bootstrap imports (bare `proto` with no args). Explicit imports, not
// `use gpui_kit::*`: the kit re-exports a `test` attribute macro that would
// shadow the builtin `#[test]` in this file's test module.
#[cfg(feature = "gui")]
use gpui_kit::{AppContext, TaskExt, application, assets, init, open_window};
#[cfg(feature = "gui")]
use proto::canvas::{CanvasView, window_options};

const USAGE: &str = "usage: proto (no args opens the canvas app; requires the `gui` feature) | proto <document.json> | proto schema [path] | proto schema --check | proto validate <project-dir> | proto validate --db <project-name> | proto projects";

/// The committed schema artifact, absolute so `--check` works from any cwd.
const COMMITTED_SCHEMA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/schemas/ir.schema.json");

/// One parsed command line.
#[derive(Debug, PartialEq, Eq)]
enum Command {
    /// `proto` (no args): open the canvas app (needs the `gui` feature).
    App,
    /// `proto <document.json>`
    Describe(String),
    /// `proto schema`
    SchemaPrint,
    /// `proto schema <path>`
    SchemaWrite(String),
    /// `proto schema --check`
    SchemaCheck,
    /// `proto validate <project-dir>`
    Validate(String),
    /// `proto validate --db <project-name>`
    ValidateDb(String),
    /// `proto projects`
    Projects,
}

fn parse_args(args: &[String]) -> Result<Command, &'static str> {
    match args {
        [] => Ok(Command::App),
        [command] if command == "schema" => Ok(Command::SchemaPrint),
        [command, flag] if command == "schema" && flag == "--check" => Ok(Command::SchemaCheck),
        [command, path] if command == "schema" => Ok(Command::SchemaWrite(path.clone())),
        [command, flag, name] if command == "validate" && flag == "--db" => {
            Ok(Command::ValidateDb(name.clone()))
        }
        [command, dir] if command == "validate" && dir != "--db" => {
            Ok(Command::Validate(dir.clone()))
        }
        [command] if command == "projects" => Ok(Command::Projects),
        [path] if path.ends_with(".json") => Ok(Command::Describe(path.clone())),
        _ => Err(USAGE),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match parse_args(&args) {
        Ok(Command::App) => app_command(),
        Ok(Command::Describe(path)) => describe_command(&path),
        Ok(Command::SchemaPrint) => {
            print!("{}", schema::ir_schema_json());
            ExitCode::SUCCESS
        }
        Ok(Command::SchemaWrite(path)) => match std::fs::write(&path, schema::ir_schema_json()) {
            Ok(()) => {
                println!("wrote {path}");
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("error: cannot write {path}: {e}");
                ExitCode::FAILURE
            }
        },
        Ok(Command::SchemaCheck) => schema_check_command(),
        Ok(Command::Validate(dir)) => validate_command(&dir),
        Ok(Command::ValidateDb(name)) => validate_db_command(&name),
        Ok(Command::Projects) => projects_command(),
        Err(usage) => {
            eprintln!("{usage}");
            ExitCode::FAILURE
        }
    }
}

/// `proto` with no args, built with the `gui` feature: run the canvas app
/// bootstrap (moved from the deleted `src/bin/proto-canvas.rs`) and return
/// success once the application loop exits.
#[cfg(feature = "gui")]
fn app_command() -> ExitCode {
    application().with_assets(assets::Assets).run(|cx| {
        init(cx);

        open_window(window_options(), cx, |window, cx| {
            cx.new(|cx| CanvasView::new(window, cx))
        })
        .detach_and_log_err(cx);
    });
    ExitCode::SUCCESS
}

/// `proto` with no args, built without the `gui` feature: there is no app to
/// open, so print a clear error and fail.
#[cfg(not(feature = "gui"))]
fn app_command() -> ExitCode {
    eprintln!(
        "error: running without arguments opens the canvas app, but this binary was built without the `gui` feature — rebuild with default features, or pass a command (see usage below)"
    );
    eprintln!("{USAGE}");
    ExitCode::FAILURE
}

/// `proto <document.json>`: parse and describe one document.
fn describe_command(path: &str) -> ExitCode {
    let Ok(source) = std::fs::read_to_string(path) else {
        eprintln!("error: cannot read {path}");
        return ExitCode::FAILURE;
    };
    match Document::from_json(&source) {
        Ok(doc) => {
            println!("{}", describe(&doc));
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("error: {path}: {err}");
            ExitCode::FAILURE
        }
    }
}

/// `proto schema --check`: the committed artifact must equal the generated
/// schema (semantic JSON comparison, like the lib.rs drift test).
fn schema_check_command() -> ExitCode {
    let Ok(committed) = std::fs::read_to_string(COMMITTED_SCHEMA) else {
        eprintln!("error: cannot read {COMMITTED_SCHEMA}");
        return ExitCode::FAILURE;
    };
    let generated = schema::ir_schema_json();
    let matches = serde_json::from_str::<serde_json::Value>(&committed)
        .ok()
        .zip(serde_json::from_str::<serde_json::Value>(&generated).ok())
        .is_some_and(|(a, b)| a == b);
    if matches {
        println!("{COMMITTED_SCHEMA} matches the generated schema");
        ExitCode::SUCCESS
    } else {
        eprintln!(
            "{COMMITTED_SCHEMA} is stale; regenerate with `proto schema schemas/ir.schema.json`"
        );
        ExitCode::FAILURE
    }
}

/// `proto validate <project-dir>`: load the directory, print every finding as
/// `severity path: [Kind] message`, exit 0/1 on the worst severity, 2 on load
/// errors.
fn validate_command(dir: &str) -> ExitCode {
    let workspace = match proto::load_project(Path::new(dir)) {
        Ok(workspace) => workspace,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(2);
        }
    };
    report_findings(&validate_workspace(&workspace))
}

/// `proto validate --db <project-name>`: load the project from the embedded
/// store at the resolved path, then the same validation and finding format as
/// the filesystem form; exit 0/1 on the worst severity, 2 on load/store
/// errors (an unknown project name, a locked store, ...).
fn validate_db_command(name: &str) -> ExitCode {
    let path = default_store_path();
    match block_on_store(validate_db_findings_at(&path, name)) {
        Ok(findings) => report_findings(&findings),
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::from(2)
        }
    }
}

/// `proto projects`: list the projects in the embedded store at the resolved
/// path, one `name<TAB>title` line each, ordered by name; exit 0 on success,
/// 2 on store errors.
fn projects_command() -> ExitCode {
    let path = default_store_path();
    match block_on_store(list_projects_at(&path)) {
        Ok(projects) => {
            if projects.is_empty() {
                println!("no projects in the store at {}", path.display());
            }
            for project in &projects {
                println!("{}\t{}", project.name, project.title);
            }
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::from(2)
        }
    }
}

/// Print every finding as `severity path: [Kind] message` and return the
/// exit code: 0 when no Error-severity finding exists, 1 otherwise. Shared
/// by the filesystem and the store-backed validate forms so both render
/// findings identically.
fn report_findings(findings: &[IrError]) -> ExitCode {
    let mut errors = 0usize;
    for finding in findings {
        println!("{}", finding.format_finding());
        if finding.severity == Severity::Error {
            errors += 1;
        }
    }
    if errors == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// Drive an async store operation to completion on a fresh tokio runtime.
/// The CLI is synchronous and has no runtime of its own; `Store::open`
/// awaits its bootstrap JoinHandle (runtime-agnostic — see
/// `src/storage/mod.rs`) and the store's dedicated runtime keeps the
/// engine's background tasks alive for the whole call, so a plain
/// `Runtime::block_on` is all the bridge needs. The runtime is dropped
/// outside any async context when the command returns.
fn block_on_store<T>(
    operation: impl std::future::Future<Output = Result<T, String>>,
) -> Result<T, String> {
    let runtime = tokio::runtime::Runtime::new()
        .map_err(|e| format!("cannot build the async runtime: {e}"))?;
    runtime.block_on(operation)
}

/// Async core of `proto projects`: open the store at `path`, list its
/// projects, and close it. Failures are mapped to user-facing messages.
async fn list_projects_at(path: &Path) -> Result<Vec<ProjectEntry>, String> {
    let store = Store::open(path).await.map_err(|e| store_error(path, e))?;
    let projects = store
        .list_projects()
        .await
        .map_err(|e| store_error(path, e));
    // Best-effort close: the read is complete; on process exit the Drop
    // safety net releases the engine regardless.
    let _ = store.close().await;
    projects
}

/// Async core of `proto validate --db <name>`: open the store at `path`,
/// load the project's workspace by name, validate it, and close the store.
async fn validate_db_findings_at(path: &Path, name: &str) -> Result<Vec<IrError>, String> {
    let store = Store::open(path).await.map_err(|e| store_error(path, e))?;
    let workspace = store
        .load_workspace(name)
        .await
        .map_err(|e| store_error(path, e));
    let _ = store.close().await;
    let workspace = workspace?;
    Ok(validate_workspace(&workspace))
}

/// Map a store failure to the user-facing message the CLI prints. `LockHeld`
/// gets explicit guidance: the embedded engine takes an exclusive lock on
/// the store directory, so the canvas app (or another process) must release
/// it before CLI store commands can run. A `Data` error (e.g. an unknown
/// project name) carries its own clear message.
fn store_error(path: &Path, error: StorageError) -> String {
    match error {
        StorageError::LockHeld { .. } => format!(
            "the store at {} is already open by another process — close the canvas app and retry (the embedded engine takes an exclusive lock on the store directory)",
            path.display()
        ),
        StorageError::Data { message } => format!("{message} (store at {})", path.display()),
        other => format!("cannot use the store at {}: {other}", path.display()),
    }
}

/// One-line summary of a parsed document.
fn describe(doc: &Document) -> String {
    match doc.id() {
        Some(id) => format!("{} \"{}\"", doc.kind(), id),
        None => doc.kind().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    /// The load-bearing example workspace used by the store round-trip tests.
    fn fixture_dir() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("examples")
            .join("hello_tabs_proto")
    }

    #[test]
    fn describe_names_kind_and_id() {
        let doc = Document::from_json(
            r#"{ "Frame": { "schema_version": "1.0.0", "id": "login",
                     "theme": { "name": "brand", "mode": "light" },
                     "viewport": { "preset": "desktop" },
                     "root": { "id": "root", "type": "page" } } }"#,
        )
        .unwrap();
        assert_eq!(describe(&doc), "Frame \"login\"");
    }

    #[test]
    fn parses_every_command_form() {
        assert_eq!(parse_args(&args(&[])), Ok(Command::App));
        assert_eq!(
            parse_args(&args(&["document.json"])),
            Ok(Command::Describe("document.json".into()))
        );
        assert_eq!(parse_args(&args(&["schema"])), Ok(Command::SchemaPrint));
        assert_eq!(
            parse_args(&args(&["schema", "schemas/ir.schema.json"])),
            Ok(Command::SchemaWrite("schemas/ir.schema.json".into()))
        );
        assert_eq!(
            parse_args(&args(&["schema", "--check"])),
            Ok(Command::SchemaCheck)
        );
        assert_eq!(
            parse_args(&args(&["validate", "examples/hello_tabs_proto"])),
            Ok(Command::Validate("examples/hello_tabs_proto".into()))
        );
        assert_eq!(
            parse_args(&args(&["validate", "--db", "hello-tabs"])),
            Ok(Command::ValidateDb("hello-tabs".into()))
        );
        assert_eq!(parse_args(&args(&["projects"])), Ok(Command::Projects));
    }

    #[test]
    fn rejects_malformed_command_lines_with_the_usage() {
        for list in [
            &["schema", "a", "b"][..],
            &["validate"][..],
            &["validate", "a", "b"][..],
            &["validate", "--db"][..],
            &["validate", "--db", "a", "b"][..],
            &["projects", "extra"][..],
            &["bogus"][..],
            &["document.txt"][..],
        ] {
            assert_eq!(parse_args(&args(list)), Err(USAGE), "{list:?}");
        }
    }

    /// The no-args app bootstrap must use the custom title-bar window
    /// options, guarding against a silent fallback to
    /// `WindowOptions::default()`, which carries no titlebar config.
    /// (Moved from the deleted `src/bin/proto-canvas.rs` test module.)
    #[cfg(feature = "gui")]
    #[test]
    fn bootstrap_uses_the_custom_title_bar_window_options() {
        use proto::canvas::APP_TITLE;

        let options = window_options();
        assert!(options.app_owns_titlebar_drag);
        let titlebar = options.titlebar.expect("titlebar options");
        assert!(titlebar.appears_transparent);
        assert_eq!(titlebar.title.as_ref().map(|t| t.as_str()), Some(APP_TITLE));
    }

    #[cfg(not(feature = "gui"))]
    #[test]
    fn app_command_without_gui_fails() {
        assert_eq!(app_command(), ExitCode::FAILURE);
    }

    /// Phase 5: the store-backed validate produces exactly the findings the
    /// filesystem validate produces on the same fixture. The fixture is
    /// ingested into a temp store (then closed, so the command logic can
    /// reopen it like a real CLI run), and both finding lists are compared;
    /// the fixture must validate with zero Error-severity findings.
    #[tokio::test(flavor = "multi_thread")]
    async fn db_validate_matches_the_filesystem_validate_on_the_fixture() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).await.expect("open store");
        let workspace = proto::load_project(&fixture_dir()).expect("load fixture");
        store.ingest_workspace(&workspace).await.expect("ingest");
        store.close().await.expect("close releases the lock");

        let filesystem = validate_workspace(&workspace);
        let from_db = validate_db_findings_at(dir.path(), "hello-tabs")
            .await
            .expect("validate from the store");
        assert_eq!(from_db, filesystem, "DB and filesystem findings differ");
        assert!(
            !from_db.iter().any(|f| f.severity == Severity::Error),
            "the fixture must have zero Error-severity findings: {from_db:#?}"
        );
    }

    /// An unknown project name is an exit-2-class error with a clear message
    /// (the command prints it prefixed with `error: ` and exits 2).
    #[tokio::test(flavor = "multi_thread")]
    async fn unknown_project_name_is_a_clear_error() {
        let dir = tempfile::tempdir().unwrap();
        let message = validate_db_findings_at(dir.path(), "no-such-project")
            .await
            .expect_err("an unknown project must fail");
        assert!(
            message.contains("`no-such-project` not found"),
            "got: {message}"
        );
        assert!(message.contains("store at"), "got: {message}");
    }

    /// While a store is open (the canvas app's situation), the CLI store
    /// commands surface the LockHeld failure as a clear, actionable message
    /// instead of a raw engine error.
    #[tokio::test(flavor = "multi_thread")]
    async fn lock_held_surfaces_a_clear_error() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path())
            .await
            .expect("first open holds the lock");
        let message = list_projects_at(dir.path())
            .await
            .expect_err("a second open of the same directory must fail");
        assert!(message.contains("already open"), "got: {message}");
        assert!(message.contains("exclusive lock"), "got: {message}");
        store.close().await.expect("close releases the lock");
    }
}
