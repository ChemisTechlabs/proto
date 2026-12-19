//! Canvas MVP: open project flow (wave 1) and board tabs (wave 2).
//!
//! Module root for the canvas renderer that interprets the IR directly
//! on top of gpui-kit (no DOM). Wave 1 adds the "Open project" flow:
//! the [`TitleBar`] carries an "Open" button that opens a native file
//! picker for a `project.json`; the picked file's parent directory is
//! loaded through [`proto::load_project`], validated through
//! [`proto::validate_workspace`], and stored in the root view state on
//! full success. Load errors, Error-severity validation findings, and
//! theme-set construction failures surface as alert dialogs; the current
//! state stays untouched. Picker cancel is a no-op.
//!
//! Wave 2 adds a [`TabBar`] directly below the [`TitleBar`] with one tab
//! per board of the open project, in `workspace.boards` order. Tab labels
//! come from the board's `meta.title`, falling back to `meta.id`. The
//! active-tab state lives in [`CanvasView`] through the pure
//! [`BoardTabs`] structure.
//!
//! Wave 3 ([`board_canvas`]) replaces the wave-2 placeholder with the real
//! board canvas: the active board renders in a scrollable container with
//! each placement as a positioned rectangle (effective viewport size and
//! label), the board background resolved through the project's default
//! theme, and an optional grid overlay. The canvas is read-only.
//!
//! Wave 4 (verification) adds two dev/test affordances and one fix: the
//! [`AUTO_OPEN_ENV`] environment variable opens a project directory at
//! startup through the same [`try_open_project`] path as the picker (the
//! gpui-kit driver cannot operate the native file picker), and a platform
//! error opening the picker now surfaces an alert dialog instead of being
//! silently dropped. The post-pick decision logic ([`try_open_project`]),
//! the picker-result classification ([`classify_picker_outcome`]) and the
//! tab state ([`BoardTabs`]) are pure — no display, no picker — so they are
//! unit-tested without a window. The native picker and dialogs themselves
//! stay untested.
//!
//! Gated behind the `gui` cargo feature (see `src/lib.rs`); default builds
//! stay free of GUI dependencies.

// Explicit imports, not `use gpui_kit::*`: the kit re-exports a `test` attribute
// macro that would shadow the builtin `#[test]` in this module's test submodule.
use crate::{IrError, Severity, ThemeSet, Workspace, load_project, validate_workspace};
use gpui_kit::component::button::Button;
use gpui_kit::component::label::Label;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::{TitleBar, WindowExt as _};
use gpui_kit::{
    App, Context, IntoElement, ParentElement, PathPromptOptions, Render, Styled, TitlebarOptions,
    Window, WindowOptions, div,
};
use std::path::{Path, PathBuf};

mod board_canvas;

/// Application and window title of the canvas app.
pub const APP_TITLE: &str = "Proto";

/// Window options for the canvas window.
///
/// Based on [`TitleBar::window_options()`] so the custom title bar owns
/// dragging and double clicks; the system titlebar stays hidden
/// (`appears_transparent`) and the window title is [`APP_TITLE`].
pub fn window_options() -> WindowOptions {
    WindowOptions {
        titlebar: Some(TitlebarOptions {
            title: Some(APP_TITLE.into()),
            ..TitleBar::title_bar_options()
        }),
        ..TitleBar::window_options()
    }
}

/// A successfully loaded and validated project, ready to be stored in the
/// root view state.
#[derive(Debug)]
pub struct LoadedProject {
    /// The loaded workspace (all project documents).
    pub workspace: Workspace,
    /// The resolved theme set built from the workspace's theme documents.
    pub themes: ThemeSet,
}

/// The outcome of attempting to open a project directory. Pure: no GUI,
/// no picker, no I/O beyond the project directory read itself.
#[derive(Debug)]
pub enum OpenProjectResult {
    /// The project loaded, validated clean (no Error-severity findings),
    /// and the theme set built successfully.
    Opened(LoadedProject),
    /// `load_project` failed; the message is ready for a dialog.
    LoadFailed(String),
    /// Error-severity validation findings block opening; each line is
    /// formatted via [`IrError::format_finding`] and ready for a dialog.
    /// Warnings are ignored this wave.
    ValidationBlocked(Vec<String>),
    /// `ThemeSet::new` failed; the message is ready for a dialog.
    ThemeFailed(String),
}

/// Attempt to load and validate a project directory. Pure and testable
/// without a display or the native picker.
///
/// The picked file's parent directory is the project directory; callers
/// pass that directory. On success returns [`OpenProjectResult::Opened`]
/// with the workspace and theme set; on any failure returns the
/// corresponding variant with dialog-ready message(s).
pub fn try_open_project(dir: &Path) -> OpenProjectResult {
    let workspace = match load_project(dir) {
        Ok(ws) => ws,
        Err(e) => return OpenProjectResult::LoadFailed(e.to_string()),
    };

    let findings = validate_workspace(&workspace);
    let errors: Vec<String> = findings
        .iter()
        .filter(|f| f.severity == Severity::Error)
        .map(IrError::format_finding)
        .collect();
    if !errors.is_empty() {
        return OpenProjectResult::ValidationBlocked(errors);
    }

    let themes = match ThemeSet::new(&workspace.themes) {
        Ok(set) => set,
        Err(e) => return OpenProjectResult::ThemeFailed(e.to_string()),
    };

    OpenProjectResult::Opened(LoadedProject { workspace, themes })
}

/// Environment variable of the dev/test auto-open affordance: when set to a
/// project directory, [`CanvasView::new`] opens that project at startup
/// through the same [`try_open_project`] path and outcome handling as the
/// picker flow. The gpui-kit driver cannot operate the native file picker,
/// so driver-driven visual verification uses this variable instead.
pub const AUTO_OPEN_ENV: &str = "PROTO_CANVAS_PROJECT";

/// Pure classification of an awaited file-picker result (the receiver of
/// `cx.prompt_for_paths`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PickerOutcome {
    /// The user picked one or more files.
    Picked(Vec<PathBuf>),
    /// The user cancelled the picker: a silent no-op.
    Cancelled,
    /// The picker channel was canceled (the picker never responded): a
    /// silent no-op.
    ChannelCanceled,
    /// The platform failed to open the picker; the message is ready for an
    /// alert dialog.
    PlatformError(String),
}

/// Classify the awaited result of a `prompt_for_paths` receiver:
///
/// - outer `Err` — the channel was canceled: [`PickerOutcome::ChannelCanceled`];
/// - inner `Err` — the platform failed to open the picker:
///   [`PickerOutcome::PlatformError`];
/// - `Ok(None)` — the user cancelled: [`PickerOutcome::Cancelled`];
/// - `Ok(Some)` — the user picked files: [`PickerOutcome::Picked`].
///
/// Generic over both error types so the decision stays pure and
/// unit-testable without gpui types.
fn classify_picker_outcome<E: std::fmt::Display, C>(
    result: Result<Result<Option<Vec<PathBuf>>, E>, C>,
) -> PickerOutcome {
    match result {
        Ok(Ok(Some(paths))) => PickerOutcome::Picked(paths),
        Ok(Ok(None)) => PickerOutcome::Cancelled,
        Ok(Err(error)) => PickerOutcome::PlatformError(error.to_string()),
        Err(_) => PickerOutcome::ChannelCanceled,
    }
}

/// Pure, unit-testable board tab state for the canvas.
///
/// One tab per board of the open project, in `workspace.boards` order.
/// The tab label is the board's `meta.title` when present, else `meta.id`.
/// The active-tab index is always valid for the current tab list:
/// building or resetting from a workspace selects the first board, and
/// selecting an out-of-range index is ignored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardTabs {
    /// Tab labels in board order.
    labels: Vec<String>,
    /// Workspace-relative paths of the boards behind the tabs, parallel to
    /// `labels`. Used to find the active board for the wave-3 canvas.
    paths: Vec<String>,
    /// Index of the active tab.
    active: usize,
}

impl BoardTabs {
    /// No tabs: no project is open.
    pub fn empty() -> Self {
        Self {
            labels: Vec::new(),
            paths: Vec::new(),
            active: 0,
        }
    }

    /// One tab per board of `workspace`, in board order; the active tab is
    /// the first board.
    pub fn from_workspace(workspace: &Workspace) -> Self {
        let labels = workspace
            .boards
            .iter()
            .map(|(_, board)| {
                board
                    .meta
                    .title
                    .clone()
                    .unwrap_or_else(|| board.meta.id.clone())
            })
            .collect();
        let paths = workspace
            .boards
            .iter()
            .map(|(path, _)| path.clone())
            .collect();
        Self {
            labels,
            paths,
            active: 0,
        }
    }

    /// Replace the tabs with those of a newly opened project; the active
    /// tab resets to the first board.
    pub fn reset(&mut self, workspace: &Workspace) {
        *self = Self::from_workspace(workspace);
    }

    /// Tab labels in board order.
    pub fn labels(&self) -> &[String] {
        &self.labels
    }

    /// Index of the active tab (0 when there are no tabs).
    pub fn active(&self) -> usize {
        self.active
    }

    /// Label of the active tab; `None` when no project is open or the
    /// project has no boards.
    pub fn active_label(&self) -> Option<&str> {
        self.labels.get(self.active).map(String::as_str)
    }

    /// Workspace-relative path of the active tab's board; `None` when
    /// there is no active tab.
    pub fn active_path(&self) -> Option<&str> {
        self.paths.get(self.active).map(String::as_str)
    }

    /// Select a tab by index. An out-of-range index is ignored and returns
    /// `false`; the active tab is unchanged.
    pub fn select(&mut self, index: usize) -> bool {
        if index < self.labels.len() {
            self.active = index;
            true
        } else {
            false
        }
    }
}

/// Root view of the canvas window.
///
/// Holds the [`TitleBar`] with an "Open" button on top, a [`TabBar`] with
/// one tab per board of the open project below it, and the content region
/// showing the active board's canvas (wave 3). With no project open there
/// is no tab bar — the content region shows a hint to use the Open button.
pub struct CanvasView {
    project: Option<LoadedProject>,
    /// Board tabs of the open project; empty while no project is open.
    tabs: BoardTabs,
}

impl CanvasView {
    /// Create the root view. Called once per window by
    /// [`gpui_kit::open_window`], which wraps it in the kit `Root`.
    ///
    /// Dev/test entry point: when the [`AUTO_OPEN_ENV`] environment variable
    /// is set, its value is treated as a project directory and opened at
    /// startup through the same [`try_open_project`] path and outcome
    /// handling as the picker flow (success stores the project and rebuilds
    /// the tabs; failure shows the same alert dialogs).
    ///
    /// The apply is deferred through a spawned task: dialogs need the kit
    /// `Root`'s component window state, which only exists after this
    /// constructor returns.
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        if let Some(dir) = std::env::var_os(AUTO_OPEN_ENV) {
            let result = try_open_project(Path::new(&dir));
            cx.spawn_in(window, async move |this, cx| {
                let _ = cx.update(|window, app| {
                    let _ = this.update(app, |view, cx| {
                        if view.apply_open_result(window, cx, result) {
                            cx.notify();
                        }
                    });
                });
            })
            .detach();
        }
        Self {
            project: None,
            tabs: BoardTabs::empty(),
        }
    }

    /// Apply the outcome of [`try_open_project`] exactly like the picker
    /// flow: on success store the project and rebuild the tabs (the active
    /// tab resets to the first board); on any failure show the matching
    /// alert dialog and leave the current state untouched.
    ///
    /// Returns `true` when a project was stored — the caller should notify.
    fn apply_open_result(
        &mut self,
        window: &mut Window,
        cx: &mut App,
        result: OpenProjectResult,
    ) -> bool {
        match result {
            OpenProjectResult::Opened(loaded) => {
                // Re-opening rebuilds the tabs from the new workspace and
                // resets the active tab to the first board. A failed open
                // never reaches this arm, so the previous project and tabs
                // stay untouched.
                self.tabs.reset(&loaded.workspace);
                self.project = Some(loaded);
                true
            }
            OpenProjectResult::LoadFailed(message) => {
                show_error_dialog(window, cx, "Cannot open project", &message);
                false
            }
            OpenProjectResult::ValidationBlocked(lines) => {
                show_error_dialog(window, cx, "Project has errors", &lines.join("\n"));
                false
            }
            OpenProjectResult::ThemeFailed(message) => {
                show_error_dialog(window, cx, "Cannot load themes", &message);
                false
            }
        }
    }

    /// The "Open" button handler: prompt for a `project.json` file, then
    /// load and validate the picked file's parent directory.
    fn open_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open project.json".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            match classify_picker_outcome(receiver.await) {
                PickerOutcome::Picked(paths) => {
                    let Some(picked) = paths.into_iter().next() else {
                        return;
                    };
                    let Some(dir) = picked.parent() else {
                        return;
                    };
                    let dir = dir.to_path_buf();

                    // Pure decision logic: load, validate, build themes. No GUI.
                    let result = try_open_project(&dir);

                    // Apply the outcome inside the window context: store on
                    // success, show an alert dialog on any failure. The
                    // current state stays untouched on failure.
                    let _ = cx.update(|window, app| {
                        let _ = this.update(app, |view, cx| {
                            if view.apply_open_result(window, cx, result) {
                                cx.notify();
                            }
                        });
                    });
                }
                PickerOutcome::PlatformError(message) => {
                    // The platform failed to open the picker at all: surface
                    // it in a dialog instead of dropping it silently.
                    let _ = cx.update(|window, app| {
                        show_error_dialog(window, app, "Cannot open file picker", &message);
                    });
                }
                // Picker cancel and channel cancellation stay silent no-ops.
                PickerOutcome::Cancelled | PickerOutcome::ChannelCanceled => {}
            }
        })
        .detach();
    }
}

/// Show an error alert dialog with the given title and message.
fn show_error_dialog(window: &mut Window, cx: &mut App, title: &str, message: &str) {
    let title = title.to_string();
    let message = message.to_string();
    window.open_alert_dialog(cx, move |alert, _, _| {
        alert
            .title(title.clone())
            .description(message.clone())
            .confirm()
    });
}

impl Render for CanvasView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title_bar = TitleBar::new().child(Label::new(APP_TITLE)).child(
            Button::new("open-project")
                .label("Open")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open_project(window, cx);
                })),
        );
        let mut root = div().flex().flex_col().size_full().child(title_bar);
        if self.project.is_some() {
            root = root
                .child(self.board_tab_bar(cx))
                .child(self.board_content());
        } else {
            root = root.child(div().flex_1().p_4().child(Label::new(
                "No project open. Click the Open button to load a project.",
            )));
        }
        root
    }
}

impl CanvasView {
    /// The [`TabBar`] with one tab per board of the open project, in
    /// `workspace.boards` order. The bar is controlled: `selected_index`
    /// mirrors [`BoardTabs::active`], and clicks flow back through
    /// [`BoardTabs::select`].
    fn board_tab_bar(&self, cx: &mut Context<Self>) -> TabBar {
        TabBar::new("board-tabs")
            .selected_index(self.tabs.active())
            .children(
                self.tabs
                    .labels()
                    .iter()
                    .map(|label| Tab::new().label(label.clone())),
            )
            .on_click(cx.listener(|this, index, _, cx| {
                this.tabs.select(*index);
                cx.notify();
            }))
    }

    /// The active board's canvas (wave 3): placements as positioned
    /// rectangles inside a scrollable container. Falls back to a plain
    /// hint when the project has no boards or the active tab's board path
    /// does not resolve to a loaded board.
    fn board_content(&self) -> impl IntoElement {
        match (&self.project, self.tabs.active_path()) {
            (Some(project), Some(path)) => {
                match project
                    .workspace
                    .boards
                    .iter()
                    .find(|(board_path, _)| board_path == path)
                {
                    Some((_, board)) => {
                        board_canvas::render_board_canvas(project, board).into_any_element()
                    }
                    None => div()
                        .flex_1()
                        .p_4()
                        .child(Label::new(format!("Board not found: {path}")))
                        .into_any_element(),
                }
            }
            _ => div()
                .flex_1()
                .p_4()
                .child(Label::new("This project has no boards."))
                .into_any_element(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A unique temp directory for one test (tests run in parallel threads).
    fn temp_dir(tag: &str) -> PathBuf {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("proto-canvas-{}-{tag}-{n}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(dir: &Path, rel: &str, content: &str) {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }

    #[test]
    fn window_options_title_the_window_proto() {
        let options = window_options();
        let titlebar = options.titlebar.expect("titlebar options");
        assert_eq!(titlebar.title.as_ref().map(|t| t.as_str()), Some(APP_TITLE));
        assert_eq!(APP_TITLE, "Proto");
    }

    #[test]
    fn window_options_let_the_title_bar_own_dragging() {
        let options = window_options();
        // Required on macOS, otherwise the system also handles title bar
        // double clicks and delays title bar clicks (TitleBar docs).
        assert!(options.app_owns_titlebar_drag);
        let titlebar = options.titlebar.expect("titlebar options");
        // The custom TitleBar replaces the system titlebar.
        assert!(titlebar.appears_transparent);
    }

    #[test]
    fn picker_outcome_classification_covers_every_await_result() {
        type Awaited = Result<Result<Option<Vec<PathBuf>>, String>, ()>;

        let picked: Awaited = Ok(Ok(Some(vec![PathBuf::from("/tmp/project.json")])));
        assert_eq!(
            classify_picker_outcome(picked),
            PickerOutcome::Picked(vec![PathBuf::from("/tmp/project.json")])
        );

        let cancelled: Awaited = Ok(Ok(None));
        assert_eq!(classify_picker_outcome(cancelled), PickerOutcome::Cancelled);

        let platform_error: Awaited = Ok(Err("no portal available".to_string()));
        assert_eq!(
            classify_picker_outcome(platform_error),
            PickerOutcome::PlatformError("no portal available".to_string())
        );

        let channel_canceled: Awaited = Err(());
        assert_eq!(
            classify_picker_outcome(channel_canceled),
            PickerOutcome::ChannelCanceled
        );
    }

    #[test]
    fn auto_open_env_var_name_is_stable() {
        assert_eq!(AUTO_OPEN_ENV, "PROTO_CANVAS_PROJECT");
    }

    #[test]
    fn malformed_project_directory_produces_a_load_error_message() {
        let dir = temp_dir("malformed");
        // A directory with no project.json at all.
        match try_open_project(&dir) {
            OpenProjectResult::LoadFailed(message) => {
                assert!(
                    message.contains("project.json"),
                    "expected project.json in message, got: {message}"
                );
            }
            other => panic!("expected LoadFailed, got {other:?}"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unparseable_project_json_produces_a_load_error_message() {
        let dir = temp_dir("parse-error");
        write(&dir, "project.json", "{ not json");
        match try_open_project(&dir) {
            OpenProjectResult::LoadFailed(message) => {
                assert!(
                    message.contains("project.json"),
                    "expected project.json in message, got: {message}"
                );
            }
            other => panic!("expected LoadFailed, got {other:?}"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn error_severity_findings_block_opening() {
        let dir = temp_dir("dangling-ref");
        // A project whose board references a frame that does not exist:
        // the loader succeeds (the board file exists) but validation
        // reports a DanglingRef error for the missing frame ref.
        write(
            &dir,
            "project.json",
            r#"{ "Project": {
                "schema_version": "1.0.0",
                "meta": { "id": "app", "name": "App", "author": "a", "created": "c", "updated": "u" },
                "defaults": { "theme": "brand", "mode": "light" },
                "boards": ["boards/main.json"]
            } }"#,
        );
        write(
            &dir,
            "boards/main.json",
            r#"{ "Board": {
                "schema_version": "1.0.0",
                "meta": { "id": "main" },
                "parent": { "project": "app" },
                "frames": [ { "id": "p1", "frame": "frames/missing.frame.json", "position": { "x": 0, "y": 0 } } ]
            } }"#,
        );
        match try_open_project(&dir) {
            OpenProjectResult::ValidationBlocked(lines) => {
                assert!(
                    !lines.is_empty(),
                    "expected at least one error line, got: {lines:?}"
                );
                assert!(
                    lines.iter().all(|l| l.starts_with("error ")),
                    "expected all error prefixes, got: {lines:?}"
                );
                assert!(
                    lines.iter().any(|l| l.contains("[DanglingRef]")),
                    "expected a DanglingRef kind, got: {lines:?}"
                );
            }
            other => panic!("expected ValidationBlocked, got {other:?}"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn valid_project_loads_and_opens() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/hello_tabs_proto");
        match try_open_project(&dir) {
            OpenProjectResult::Opened(loaded) => {
                assert!(loaded.workspace.project.is_some());
                assert_eq!(loaded.workspace.boards.len(), 2);
                assert_eq!(loaded.workspace.frames.len(), 2);
                assert_eq!(loaded.workspace.themes.len(), 1);
            }
            OpenProjectResult::LoadFailed(m) => panic!("unexpected load error: {m}"),
            OpenProjectResult::ValidationBlocked(lines) => {
                panic!("unexpected validation errors: {lines:?}")
            }
            OpenProjectResult::ThemeFailed(m) => panic!("unexpected theme error: {m}"),
        }
    }

    #[test]
    fn hello_tabs_proto_yields_hello_and_list_tabs() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/hello_tabs_proto");
        let workspace = load_project(&dir).expect("load hello_tabs_proto");
        let tabs = BoardTabs::from_workspace(&workspace);
        assert_eq!(tabs.labels(), &["Hello".to_string(), "List".to_string()]);
        assert_eq!(tabs.active(), 0);
        assert_eq!(tabs.active_label(), Some("Hello"));
        assert_eq!(tabs.active_path(), Some("hello.board.json"));
    }

    #[test]
    fn board_without_title_falls_back_to_its_id() {
        let dir = temp_dir("no-title");
        write(
            &dir,
            "project.json",
            r#"{ "Project": {
                "schema_version": "1.0.0",
                "meta": { "id": "app", "name": "App", "author": "a", "created": "c", "updated": "u" },
                "defaults": { "theme": "brand", "mode": "light" },
                "boards": ["boards/main.json"]
            } }"#,
        );
        write(
            &dir,
            "boards/main.json",
            r#"{ "Board": {
                "schema_version": "1.0.0",
                "meta": { "id": "main" },
                "parent": { "project": "app" },
                "frames": []
            } }"#,
        );
        let workspace = load_project(&dir).expect("load temp project");
        let tabs = BoardTabs::from_workspace(&workspace);
        assert_eq!(tabs.labels(), &["main".to_string()]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn opening_a_new_project_resets_active_to_the_first_board() {
        let hello = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/hello_tabs_proto");
        let catalog =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/component_catalog_proto");
        let hello_ws = load_project(&hello).expect("load hello_tabs_proto");
        let catalog_ws = load_project(&catalog).expect("load component_catalog_proto");
        let mut tabs = BoardTabs::from_workspace(&hello_ws);
        assert!(tabs.select(1));
        assert_eq!(tabs.active(), 1);
        tabs.reset(&catalog_ws);
        assert_eq!(tabs.active(), 0);
        assert_eq!(tabs.labels(), &["Component Catalog".to_string()]);
        assert_eq!(tabs.active_label(), Some("Component Catalog"));
    }

    #[test]
    fn selecting_a_tab_changes_the_active_index() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/hello_tabs_proto");
        let workspace = load_project(&dir).expect("load hello_tabs_proto");
        let mut tabs = BoardTabs::from_workspace(&workspace);
        assert!(tabs.select(1));
        assert_eq!(tabs.active(), 1);
        assert_eq!(tabs.active_label(), Some("List"));
        assert_eq!(tabs.active_path(), Some("list.board.json"));
        assert!(tabs.select(0));
        assert_eq!(tabs.active(), 0);
        assert_eq!(tabs.active_label(), Some("Hello"));
    }

    #[test]
    fn selecting_an_out_of_range_tab_is_ignored() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/hello_tabs_proto");
        let workspace = load_project(&dir).expect("load hello_tabs_proto");
        let mut tabs = BoardTabs::from_workspace(&workspace);
        assert!(!tabs.select(2));
        assert!(!tabs.select(usize::MAX));
        assert_eq!(tabs.active(), 0);
        assert_eq!(tabs.active_label(), Some("Hello"));

        let mut empty = BoardTabs::empty();
        assert!(!empty.select(0));
        assert_eq!(empty.active_label(), None);
        assert_eq!(empty.active_path(), None);
    }

    #[test]
    fn theme_set_failure_surfaces_as_validation_blocking() {
        let dir = temp_dir("bad-themes");
        // Two theme documents sharing the same (name, mode) pair:
        // ThemeSet::new rejects them, and validate_workspace surfaces
        // the failure as an Error-severity finding, so opening is
        // blocked at the validation step (the ThemeFailed variant is
        // defense-in-depth and unreachable while validate_workspace
        // checks themes first).
        write(
            &dir,
            "project.json",
            r#"{ "Project": {
                "schema_version": "1.0.0",
                "meta": { "id": "app", "name": "App", "author": "a", "created": "c", "updated": "u" },
                "defaults": { "theme": "brand", "mode": "light" },
                "boards": ["boards/main.json"],
                "themes": ["a.theme.json", "b.theme.json"]
            } }"#,
        );
        write(
            &dir,
            "boards/main.json",
            r#"{ "Board": {
                "schema_version": "1.0.0",
                "meta": { "id": "main" },
                "parent": { "project": "app" },
                "frames": []
            } }"#,
        );
        let theme =
            r#"{ "Theme": { "schema_version": "1.0.0", "name": "brand", "mode": "light" } }"#;
        write(&dir, "a.theme.json", theme);
        write(&dir, "b.theme.json", theme);
        match try_open_project(&dir) {
            OpenProjectResult::ValidationBlocked(lines) => {
                assert!(
                    lines
                        .iter()
                        .any(|l| l.contains("DuplicateId") || l.contains("duplicate theme")),
                    "expected a duplicate-theme error, got: {lines:?}"
                );
            }
            other => panic!("expected ValidationBlocked, got {other:?}"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
