//! Project directory loader: scans a project directory into a [`Workspace`].
//!
//! Layout (docs/ir-project.md): `project.json` (required) at the root carries
//! the centralized `schema_version` and the explicit `boards` list (the board
//! set, order = menu order), plus optional `frames`/`themes` path lists.
//! Files may sit at the same level or in subdirectories — the flatten layout
//! (`hello.board.json` next to `project.json`) and the classic subdirectory
//! layout (`boards/main.json`) both load. When the `frames`/`themes` lists
//! are absent, the loader discovers those documents by a recursive root-tag
//! scan (dot/underscore-prefixed entries, the `assets_root` and
//! `components_dir` subtrees, `project.json` and `design_system.json` are
//! skipped; non-IR JSON such as mock fixtures is skipped). `components_dir`
//! (when set) is scanned for registry files and an optional
//! `design_system.json` loads by fixed name, as before. Every listed file
//! parses through [`Document::from_json`] and its root kind tag must match
//! the kind the reference expects.
//!
//! The loader is pure I/O plus kind checking: semantic validation happens in
//! [`crate::validate::validate_workspace`], which consumes the [`Workspace`]
//! this module builds. Workspace keys are relative file paths with `/`
//! separators (`boards/main.json`, `hello.frame.json`), the path form the
//! cross-document references use. A missing `project.json` or a missing
//! listed file is an error; the validator reports dangling references for
//! whatever the project then lacks.

use crate::document::{Document, Project};
use crate::validate::Workspace;
use std::fmt;
use std::path::{Path, PathBuf};

/// Why a project directory failed to load. Structured so callers (the CLI,
/// later the MCP host) can react per category; every variant carries the
/// file path involved.
#[derive(Debug)]
pub enum LoadError {
    /// A file (or directory scan) could not be read: missing `project.json`,
    /// permissions, I/O failure.
    Io {
        /// The path that could not be read.
        path: PathBuf,
        /// The underlying I/O error.
        source: std::io::Error,
    },
    /// A file was read but did not parse as an IR document.
    Parse {
        /// The file that failed to parse.
        path: PathBuf,
        /// The serde error message.
        message: String,
    },
    /// A file parsed as a document kind other than the one its location
    /// expects (e.g. a `Frame` document in `boards/`).
    KindMismatch {
        /// The file holding the wrong kind.
        path: PathBuf,
        /// The kind the location expects (`Board`, `Frame`, ...).
        expected: &'static str,
        /// The kind the root tag actually declared.
        found: &'static str,
    },
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LoadError::Io { path, source } => {
                write!(f, "cannot read {}: {source}", path.display())
            }
            LoadError::Parse { path, message } => {
                write!(f, "cannot parse {}: {message}", path.display())
            }
            LoadError::KindMismatch {
                path,
                expected,
                found,
            } => write!(
                f,
                "{}: expected a {expected} document, found {found}",
                path.display()
            ),
        }
    }
}

impl std::error::Error for LoadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            LoadError::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// Load a whole project directory into a [`Workspace`].
///
/// Reads `project.json` (required), then loads boards from the explicit
/// `boards` list, frames and themes from their optional path lists (or from
/// a recursive root-tag scan when a list is absent), registries from the
/// `components_dir` scan (when set) and an optional `design_system.json`.
/// Reads `project.json` (required), then loads boards from the explicit
/// `boards` list, frames and themes from their optional path lists (or from
/// a recursive root-tag scan when a list is absent), registries from the
/// `components_dir` scan (when set) and an optional `design_system.json`.
pub fn load_project(dir: &Path) -> Result<Workspace, LoadError> {
    let mut ws = Workspace::default();

    let project = match read_document(&dir.join("project.json"), "Project")? {
        Document::Project(project) => project,
        _ => unreachable!("kind checked by read_document"),
    };

    // Boards load exclusively from the explicit list (order = menu order).
    for rel in &project.boards {
        match read_document(&dir.join(rel), "Board")? {
            Document::Board(board) => ws.boards.push((rel.clone(), board)),
            _ => unreachable!("kind checked by read_document"),
        }
    }

    // Frames and themes: explicit path lists when present, recursive
    // root-tag scan fallback otherwise (same level or subdirectories).
    let frame_files = match &project.frames {
        Some(list) => list.clone(),
        None => scan_for_kind(dir, &project, "Frame")?,
    };
    for rel in frame_files {
        match read_document(&dir.join(&rel), "Frame")? {
            Document::Frame(frame) => ws.frames.push((rel, *frame)),
            _ => unreachable!("kind checked by read_document"),
        }
    }
    let theme_files = match &project.themes {
        Some(list) => list.clone(),
        None => scan_for_kind(dir, &project, "Theme")?,
    };
    for rel in theme_files {
        match read_document(&dir.join(&rel), "Theme")? {
            Document::Theme(theme) => ws.themes.push(theme),
            _ => unreachable!("kind checked by read_document"),
        }
    }

    // Project component registries: directory scan when components_dir is set.
    if let Some(components_dir) = &project.components_dir {
        for (key, path) in scan_json_files(dir, components_dir)? {
            match read_document(&path, "ComponentRegistry")? {
                Document::ComponentRegistry(registry) => ws.registries.push((key, registry)),
                _ => unreachable!("kind checked by read_document"),
            }
        }
    }

    let ds_path = dir.join("design_system.json");
    if ds_path.is_file() {
        match read_document(&ds_path, "DesignSystem")? {
            Document::DesignSystem(ds) => ws.design_system = Some(ds),
            _ => unreachable!("kind checked by read_document"),
        }
    }

    ws.project = Some(project);
    Ok(ws)
}

/// Read and parse one document file, verifying its root kind tag.
fn read_document(path: &Path, expected: &'static str) -> Result<Document, LoadError> {
    let source = std::fs::read_to_string(path).map_err(|source| LoadError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let document = Document::from_json(&source).map_err(|e| LoadError::Parse {
        path: path.to_path_buf(),
        message: e.to_string(),
    })?;
    let found = document.kind();
    if found != expected {
        return Err(LoadError::KindMismatch {
            path: path.to_path_buf(),
            expected,
            found,
        });
    }
    Ok(document)
}

/// The `*.json` files of one project subdirectory, as `(key, path)` pairs
/// sorted by key. The key is the relative path with `/` separators
/// (`boards/main.json`), the form the references use. A missing directory
/// scans as empty; other scan failures are [`LoadError::Io`].
fn scan_json_files(dir: &Path, sub: &str) -> Result<Vec<(String, PathBuf)>, LoadError> {
    let sub_dir = dir.join(sub);
    let entries = match std::fs::read_dir(&sub_dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => {
            return Err(LoadError::Io {
                path: sub_dir,
                source,
            });
        }
    };
    let mut files = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|source| LoadError::Io {
            path: sub_dir.clone(),
            source,
        })?;
        let path = entry.path();
        if !path.is_file() || path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        files.push((format!("{sub}/{name}"), path));
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(files)
}

/// Recursive fallback discovery of one document kind (`Frame` or `Theme`).
///
/// Walks the project directory; skips dot/underscore-prefixed entries, the
/// `assets_root` and `components_dir` subtrees, `project.json` and
/// `design_system.json`. A `*.json` file joins the result when its root kind
/// tag equals `kind`; other JSON files (mock fixtures, foreign documents,
/// malformed JSON) are skipped — dangling references surface later as
/// validation findings. Returned keys are relative paths with `/` separators,
/// sorted for determinism.
fn scan_for_kind(dir: &Path, project: &Project, kind: &str) -> Result<Vec<String>, LoadError> {
    let mut skip_dirs: Vec<PathBuf> = Vec::new();
    if let Some(assets) = &project.assets_root {
        skip_dirs.push(dir.join(assets));
    }
    if let Some(components) = &project.components_dir {
        skip_dirs.push(dir.join(components));
    }
    let mut found = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        let entries = std::fs::read_dir(&current).map_err(|source| LoadError::Io {
            path: current.clone(),
            source,
        })?;
        for entry in entries {
            let entry = entry.map_err(|source| LoadError::Io {
                path: current.clone(),
                source,
            })?;
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || name.starts_with('_') {
                continue;
            }
            if path.is_dir() {
                if !skip_dirs.contains(&path) {
                    stack.push(path);
                }
                continue;
            }
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            if path == dir.join("project.json") || path == dir.join("design_system.json") {
                continue;
            }
            let Ok(source) = std::fs::read_to_string(&path) else {
                continue;
            };
            if root_tag(&source).as_deref() == Some(kind) {
                let rel = path
                    .strip_prefix(dir)
                    .map(|p| p.to_string_lossy().replace('\\', "/"))
                    .unwrap_or(name);
                found.push(rel);
            }
        }
    }
    found.sort();
    Ok(found)
}

/// The root kind tag of a JSON document: the single top-level key besides
/// the optional `$schema` hint (which sits next to the tag at the file
/// root). `None` for anything else (mock data, arrays, malformed JSON,
/// multi-tag roots).
fn root_tag(source: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(source).ok()?;
    let object = value.as_object()?;
    let mut tags = object.keys().filter(|k| k.as_str() != "$schema");
    let tag = tags.next()?;
    if tags.next().is_some() {
        return None;
    }
    Some(tag.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::validate::{Severity, validate_workspace};
    use std::sync::atomic::{AtomicUsize, Ordering};

    const PROJECT: &str = r#"{ "Project": {
        "schema_version": "1.0.0",
        "meta": { "id": "app", "name": "App", "author": "a", "created": "c", "updated": "u" },
        "defaults": { "theme": "brand", "mode": "light" },
        "boards": ["boards/main.json"],
        "components_dir": "components",
        "assets_root": "assets"
    } }"#;

    const PROJECT_NO_BOARDS: &str = r#"{ "Project": {
        "schema_version": "1.0.0",
        "meta": { "id": "app", "name": "App", "author": "a", "created": "c", "updated": "u" },
        "defaults": { "theme": "brand", "mode": "light" },
        "boards": []
    } }"#;

    const BOARD: &str = r#"{ "Board": {
        "schema_version": "1.0.0",
        "meta": { "id": "main" },
        "parent": { "project": "app" },
        "frames": []
    } }"#;

    const FRAME: &str = r#"{ "Frame": {
        "schema_version": "1.0.0",
        "id": "login",
        "theme": { "name": "brand", "mode": "light" },
        "viewport": { "preset": "desktop" },
        "root": { "id": "root", "type": "page" }
    } }"#;

    const REGISTRY: &str =
        r#"{ "ComponentRegistry": { "schema_version": "1.0.0", "components": {} } }"#;

    const DESIGN_SYSTEM: &str = r#"{ "DesignSystem": {
        "schema_version": "1.0.0",
        "meta": { "id": "default" },
        "parent": { "project": "app" },
        "theme": "brand",
        "components": []
    } }"#;

    const THEME: &str =
        r#"{ "Theme": { "schema_version": "1.0.0", "name": "brand", "mode": "light" } }"#;

    /// A unique temp directory for one test (tests run in parallel threads).
    fn temp_dir(tag: &str) -> PathBuf {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("proto-loader-{}-{tag}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(dir: &Path, rel: &str, content: &str) {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }

    #[test]
    fn loads_a_minimal_project_tree() {
        let dir = temp_dir("full");
        write(&dir, "project.json", PROJECT);
        write(&dir, "boards/main.json", BOARD);
        write(&dir, "frames/login.json", FRAME);
        write(&dir, "components/registry.json", REGISTRY);
        write(&dir, "design_system.json", DESIGN_SYSTEM);
        write(&dir, "themes/brand.json", THEME);
        // Non-JSON files and subdirectories are ignored.
        write(&dir, "frames/notes.txt", "not a document");
        std::fs::create_dir_all(dir.join("frames/nested")).unwrap();

        let ws = load_project(&dir).unwrap_or_else(|e| panic!("load: {e}"));
        assert!(ws.project.is_some());
        assert_eq!(ws.boards.len(), 1);
        assert_eq!(ws.boards[0].0, "boards/main.json");
        assert_eq!(ws.frames.len(), 1);
        assert_eq!(ws.frames[0].0, "frames/login.json");
        assert_eq!(ws.registries.len(), 1);
        assert_eq!(ws.registries[0].0, "components/registry.json");
        assert!(ws.design_system.is_some());
        assert_eq!(ws.themes.len(), 1);
        assert_eq!(ws.themes[0].name, "brand");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_optional_files_and_directories_are_fine() {
        let dir = temp_dir("minimal");
        write(&dir, "project.json", PROJECT_NO_BOARDS);

        let ws = load_project(&dir).unwrap_or_else(|e| panic!("load: {e}"));
        assert!(ws.project.is_some());
        assert!(ws.boards.is_empty());
        assert!(ws.frames.is_empty());
        assert!(ws.registries.is_empty());
        assert!(ws.design_system.is_none());
        assert!(ws.themes.is_empty());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_project_json_is_an_io_error_with_the_path() {
        let dir = temp_dir("no-project");
        let err = load_project(&dir).unwrap_err();
        match &err {
            LoadError::Io { path, .. } => {
                assert!(path.ends_with("project.json"), "got: {}", path.display());
            }
            other => panic!("expected Io, got {other:?}"),
        }
        assert!(err.to_string().contains("project.json"), "got: {err}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn kind_mismatch_surfaces_the_path_and_both_kinds() {
        let dir = temp_dir("kind-mismatch");
        write(&dir, "project.json", PROJECT);
        // A Frame document where a Board is expected.
        write(&dir, "boards/main.json", FRAME);

        let err = load_project(&dir).unwrap_err();
        match &err {
            LoadError::KindMismatch {
                path,
                expected,
                found,
            } => {
                assert!(
                    path.ends_with("boards/main.json"),
                    "got: {}",
                    path.display()
                );
                assert_eq!(*expected, "Board");
                assert_eq!(*found, "Frame");
            }
            other => panic!("expected KindMismatch, got {other:?}"),
        }
        let shown = err.to_string();
        assert!(shown.contains("boards/main.json"), "got: {shown}");
        assert!(
            shown.contains("expected a Board document, found Frame"),
            "got: {shown}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parse_errors_surface_the_path() {
        // A listed file that fails to parse is a load error carrying the path.
        let dir = temp_dir("parse-error");
        let project = r#"{ "Project": {
            "schema_version": "1.0.0",
            "meta": { "id": "app", "name": "App", "author": "a", "created": "c", "updated": "u" },
            "defaults": { "theme": "brand", "mode": "light" },
            "boards": [],
            "frames": ["frames/bad.json"]
        } }"#;
        write(&dir, "project.json", project);
        write(&dir, "frames/bad.json", "{ not json");

        let err = load_project(&dir).unwrap_err();
        match &err {
            LoadError::Parse { path, message } => {
                assert!(path.ends_with("frames/bad.json"), "got: {}", path.display());
                assert!(!message.is_empty());
            }
            other => panic!("expected Parse, got {other:?}"),
        }
        assert!(err.to_string().contains("frames/bad.json"), "got: {err}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// End-to-end proof of token resolution: each flatten example loaded from
    /// disk through `load_project`, then validated with the loaded themes —
    /// every frame token ref must resolve.
    #[test]
    fn hello_tabs_proto_loads_and_validates_with_themes() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/hello_tabs_proto");
        let ws = load_project(&dir).unwrap_or_else(|e| panic!("load: {e}"));
        assert!(ws.project.is_some());
        assert_eq!(ws.boards.len(), 2);
        assert_eq!(ws.frames.len(), 2);
        assert_eq!(ws.registries.len(), 0);
        assert!(ws.design_system.is_none());
        assert_eq!(ws.themes.len(), 1);

        let findings = validate_workspace(&ws);
        let errors: Vec<_> = findings
            .iter()
            .filter(|f| f.severity == Severity::Error)
            .collect();
        assert!(errors.is_empty(), "expected no errors, got {errors:#?}");
    }

    #[test]
    fn component_catalog_proto_loads_and_validates_with_themes() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/component_catalog_proto");
        let ws = load_project(&dir).unwrap_or_else(|e| panic!("load: {e}"));
        assert!(ws.project.is_some());
        assert_eq!(ws.boards.len(), 1);
        assert_eq!(ws.frames.len(), 1);
        // The base light mode plus the dark override-mode document.
        assert_eq!(ws.themes.len(), 2);

        let findings = validate_workspace(&ws);
        let errors: Vec<_> = findings
            .iter()
            .filter(|f| f.severity == Severity::Error)
            .collect();
        assert!(errors.is_empty(), "expected no errors, got {errors:#?}");
    }

    #[test]
    fn image_gallery_proto_loads_and_validates_with_its_assets_root() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/image_gallery_proto");
        let ws = load_project(&dir).unwrap_or_else(|e| panic!("load: {e}"));
        assert!(ws.project.is_some());
        assert_eq!(ws.boards.len(), 1);
        assert_eq!(ws.frames.len(), 1);
        assert_eq!(ws.themes.len(), 1);
        // The assets root is declared and holds the fixture images; the
        // asset files themselves are not IR documents and never load.
        let project = ws.project.as_ref().unwrap();
        assert_eq!(project.assets_root.as_deref(), Some("assets"));
        assert!(dir.join("assets/stripe.png").is_file());
        assert!(dir.join("assets/stripe.jpg").is_file());

        let findings = validate_workspace(&ws);
        let errors: Vec<_> = findings
            .iter()
            .filter(|f| f.severity == Severity::Error)
            .collect();
        assert!(errors.is_empty(), "expected no errors, got {errors:#?}");
    }

    /// Every `$...` ref used anywhere in the flatten examples must resolve
    /// through the loaded themes in every loaded mode.
    #[test]
    fn every_fixture_token_ref_resolves_in_every_loaded_mode() {
        for example_dir in [
            "hello_tabs_proto",
            "component_catalog_proto",
            "image_gallery_proto",
        ] {
            let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("examples")
                .join(example_dir);
            let ws = load_project(&dir).unwrap_or_else(|e| panic!("load: {e}"));
            let set = crate::theme::ThemeSet::new(&ws.themes).unwrap();

            // Collect every `$...` string value of every fixture file.
            let mut refs = std::collections::BTreeSet::new();
            let mut stack = vec![dir.clone()];
            while let Some(current) = stack.pop() {
                for entry in std::fs::read_dir(&current).unwrap() {
                    let path = entry.unwrap().path();
                    if path.is_dir() {
                        stack.push(path);
                        continue;
                    }
                    if path.extension().and_then(|e| e.to_str()) != Some("json") {
                        continue;
                    }
                    let value: serde_json::Value =
                        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
                    collect_token_refs(&value, &mut refs);
                }
            }
            assert!(
                !refs.is_empty(),
                "{example_dir}: no token refs found — test is vacuous"
            );

            for theme in &ws.themes {
                let theme_ref = crate::document::ThemeRef {
                    name: theme.name.clone(),
                    mode: theme.mode.clone(),
                };
                for reference in &refs {
                    set.resolve_token(&theme_ref, reference)
                        .unwrap_or_else(|e| {
                            panic!(
                                "`{reference}` does not resolve in mode `{}`: {e}",
                                theme.mode
                            )
                        });
                }
            }
        }
    }

    #[test]
    fn flatten_layout_discovers_structure_files_by_scan() {
        // No frames/themes lists: the recursive root-tag scan finds structure
        // files sitting next to project.json (flatten layout).
        let dir = temp_dir("flatten");
        let project = r#"{ "Project": {
            "schema_version": "1.0.0",
            "meta": { "id": "app", "name": "App", "author": "a", "created": "c", "updated": "u" },
            "defaults": { "theme": "brand", "mode": "light" },
            "boards": ["hello.board.json"]
        } }"#;
        write(&dir, "project.json", project);
        write(&dir, "hello.board.json", BOARD);
        write(&dir, "hello.frame.json", FRAME);
        write(&dir, "brand.theme.json", THEME);
        // Non-IR JSON is skipped by the scan.
        write(&dir, "fixtures/mock.json", r#"{ "rows": [1, 2, 3] }"#);

        let ws = load_project(&dir).unwrap_or_else(|e| panic!("load: {e}"));
        assert_eq!(ws.boards.len(), 1);
        assert_eq!(ws.boards[0].0, "hello.board.json");
        assert_eq!(ws.frames.len(), 1);
        assert_eq!(ws.frames[0].0, "hello.frame.json");
        assert_eq!(ws.themes.len(), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn root_schema_hint_is_accepted_by_parse_and_scan() {
        // Every file carries the optional root `$schema` hint next to the
        // kind tag: the parser drops it and the root-tag scan still
        // discovers the structure files.
        fn hinted(doc: &str) -> String {
            doc.replacen('{', "{ \"$schema\": \"../../schemas/ir.schema.json\", ", 1)
        }

        let dir = temp_dir("schema-hint");
        let project = r#"{ "Project": {
            "schema_version": "1.0.0",
            "meta": { "id": "app", "name": "App", "author": "a", "created": "c", "updated": "u" },
            "defaults": { "theme": "brand", "mode": "light" },
            "boards": ["hello.board.json"]
        } }"#;
        write(&dir, "project.json", &hinted(project));
        write(&dir, "hello.board.json", &hinted(BOARD));
        write(&dir, "hello.frame.json", &hinted(FRAME));
        write(&dir, "brand.theme.json", &hinted(THEME));

        let ws = load_project(&dir).unwrap_or_else(|e| panic!("load: {e}"));
        assert_eq!(ws.boards.len(), 1);
        assert_eq!(ws.frames.len(), 1);
        assert_eq!(ws.themes.len(), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_listed_file_is_an_io_error_with_the_path() {
        let dir = temp_dir("missing-listed");
        write(&dir, "project.json", PROJECT); // lists boards/main.json; nothing written

        let err = load_project(&dir).unwrap_err();
        match &err {
            LoadError::Io { path, .. } => {
                assert!(
                    path.ends_with("boards/main.json"),
                    "got: {}",
                    path.display()
                );
            }
            other => panic!("expected Io, got {other:?}"),
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Collect every string value starting with `$` (token refs; the DTCG
    /// `$value`/`$type` spellings are object keys, never values).
    fn collect_token_refs(value: &serde_json::Value, out: &mut std::collections::BTreeSet<String>) {
        match value {
            serde_json::Value::String(s) => {
                if s.starts_with('$') {
                    out.insert(s.clone());
                }
            }
            serde_json::Value::Array(items) => {
                for item in items {
                    collect_token_refs(item, out);
                }
            }
            serde_json::Value::Object(map) => {
                for value in map.values() {
                    collect_token_refs(value, out);
                }
            }
            _ => {}
        }
    }
}
