//! Validation pass over the typed structs: the document is accepted or
//! rejected as a whole (docs/ir-lifecycle.md §2).
//!
//! Covered here — pipeline steps 2, 3, 4, 6 (when themes are loaded), 7 and 8:
//!
//! 2. **Type resolution**: `type` is a primitive of the closed vocabulary or a
//!    registered component, resolved frame-local `components` > project
//!    `components_dir` > primitives. Unknown type = error; a component id equal
//!    to a primitive name = error (it would shadow the primitive); an id
//!    declared in two registry files = error; `_`-prefixed registry files are
//!    reserved system files and never scanned as user content.
//! 3. **Props**: stored typed ([`crate::primitives::Props`], tagged by the
//!    primitive name; a component instance keeps a map). Parse enforces the
//!    per-primitive struct (`deny_unknown_fields`, required fields, value
//!    kinds, tag-vs-`type` match); this pass checks that instance props sit in
//!    the component's `props_schema` (or are placement geometry of its root).
//! 4. **Components**: every `@props.x` hole in a body declared in
//!    `props_schema`; instance props inside the schema (or placement geometry,
//!    see below); variation props inside the schema; `props_schema` type
//!    expressions parse (the docs/ir-components.md grammar) and instance and
//!    variation prop values type-check against them; `@events.x` holes
//!    declared in the component's `events`.
//! 5. **Events** (partial): event names checked against the per-primitive
//!    contract table (docs/ir-data-events.md §2) and, for component
//!    instances, against the declaring component's `events`. Escape hatch
//!    (Wave 3D2): structural primitives (`page`, `container`, `text`,
//!    `image`) accept event keys when the node sets an explicit `a11y.role`
//!    — the hand-composed control of docs/ir-primitives.md §1.
//! 6. **Tokens**: with [`ValidationContext::themes`] loaded, every `$...` ref
//!    of a frame document resolves against the frame's `theme` through
//!    [`ThemeSet::resolve_token`]; without themes, refs are shape-checked at
//!    parse only. Spacing props (`gap`, `row_gap`, `col_gap`, `padding`,
//!    `margin`) must reference the `$space.*` group in every mode.
//! 7. **`states`** only on the 7 interactive primitives, state names valid for
//!    the type.
//! 8. **a11y** `label` present on interactive primitives; leaves reject
//!    non-empty `children`.
//!
//! Also checked because it is pure structure, no external input: binding
//! targets (`style.<key>`, a prop name, or one of the documented two-way
//! combinations), `repeat`/`visible`/`options` reference shape, `options` only
//! on `select`, semver shape and major-version gate of `schema_version`
//! ([`CURRENT_SCHEMA_VERSION`]).
//!
//! **Bodies and id scope.** A *body* is one id namespace: a frame's root tree
//! (one scope, including the inline children of component instances) and each
//! component body separately (frame-local components in `frame.components`,
//! each component in a registry). Node ids are unique within a body
//! (`DuplicateId`); a component instance contributes its own id and its inline
//! children to the enclosing body, but the component *definition's* tree is
//! validated as its own body and never walked from the instance. Id-keyed
//! references — `StateLayer::Full.nodes` keys, `FrameState.overrides` keys,
//! `Breakpoint.overrides` keys, class state-layer node keys, overlay `anchor`
//! and stack `position.anchor` values — must point into the SAME body; a
//! reference that matches only a component definition's inner id is a
//! `DanglingRef` error.
//!
//! **Frame envelope.** State vars declare a kind from the documented scalar
//! vocabulary (`string`, `number`, `bool` — docs/ir-components.md, "the same
//! vocabulary as state vars") and a default matching that kind; frame states
//! set only declared state paths; `data.source` enforces the documented
//! combinations (`inline`+`value`, `mock`+`fixtures`, `api`+`endpoint`);
//! `node.class` names must be declared in the frame's `classes` (frame bodies
//! only — a registry component's classes resolve at the using frame).
//!
//! **Parent-context rules.** `columns` is required when a box has
//! `layout: "grid"`; `position` (stack placement) is only valid inside a
//! `layout: "stack"` parent; `span` (grid cell placement) is only valid
//! inside a `layout: "grid"` parent, never on an `overlay` (it escapes the
//! flow) and never combined with `repeat` (every instance would claim the
//! same cell); `wrap` is only valid on `row`/`column` layouts;
//! radios of one group bind the same state path (docs/ir-primitives.md).
//! Context checks skip silently when the parent layout is a hole/ref.
//!
//! **Grid span checks.** For a statically-`grid` box with a statically-known
//! track list, every direct child's literal `span` is checked against the
//! declared tracks: a column beyond the track count, a cell another child's
//! explicit span already claimed, a row claimed by more children than there
//! are columns, and any span at all on an auto-fit grid (a single adaptive
//! track — its column count resolves from the available width at layout
//! time) are hard errors. The checks run the same placement algorithm the
//! renderer uses ([`assign_grid_cells`]), over the declared child list —
//! visibility-blind (a `visible` prop is runtime state) and excluding
//! overlay children (they escape the flow and consume no cell). Spans
//! holding a hole/ref are unresolved at validation time: the checks skip
//! them and the renderer resolves them at render time.
//!
//! **Instance geometry.** `class`, `style`, `states` and `bindings` of an
//! instance already merge onto the component root (docs/ir-components.md); the
//! same holds for placement geometry: layout/sizing/spacing props of a
//! component instance apply to the root when the root carries that prop. Every
//! other instance prop must be declared in `props_schema`. Without this rule
//! the two places that place a component in a layout (outer `margin`, an
//! explicit `width`/`height`) would have no expression at all.
//!
//! **Out of scope, deliberately not implemented in this pass:**
//!
//! - token resolution for non-frame documents: registries, design systems,
//!   boards and projects carry no theme context of their own (a registry's
//!   tokens resolve at the using frame); their `$...` refs stay
//!   shape-checked only;
//! - event values are not checked against the Rhai host function registry,
//!   and payload signatures against the primitive contract are not checked
//!   (step 5 is partially implemented: event NAMES are checked against the
//!   per-primitive contract table and component `events` declarations, and
//!   `@events.x` holes against the declaring component — the Rhai fn
//!   signature registry remains out of scope);
//! - version migration `v1 -> v2 -> ...` (docs/ir-lifecycle.md §3): the gate
//!   rejects majors other than [`CURRENT_SCHEMA_VERSION`]; the migration
//!   skeleton lands in a later wave;
//! - non-finite floats inside typed `Number` prop fields (slider `min/max`,
//!   sizing composites): only `IrValue` trees are walked (style values, state
//!   defaults, inline data, variation props, instance props maps, option
//!   values) — JSON cannot produce non-finite floats, this guards
//!   programmatically built documents;
//! - parent-context checks on instance-map placement props (typed box props
//!   only);
//! - SurrealDB ingest (task #3).
//!
//! **`@`-ref scope validation (Wave 3D1b B9/B10).** Every string-bearing
//! position is scanned uniformly through [`classify_ref`] and one set of
//! scope rules, innermost scope first:
//!
//! 1. repeat/select-option alias scope — `@<alias>.<field>` where `<alias>`
//!    is an enclosing `repeat.as` or `options.as` (the alias scopes over the
//!    declaring node itself and its subtree; `repeat.over`/`options.over`
//!    are evaluated in the ENCLOSING scope);
//! 2. `@option.*` inside select option templates only;
//! 3. component holes `@props.x`/`@events.x` — only inside component bodies,
//!    checked against the component's `props_schema` / `events` declaration;
//! 4. frame state vars — any other `@<path>` must match a declared
//!    `frame.state` path;
//! 5. frame data — `@data.<path>` must match a declared frame data name
//!    (inline map keys; bare `@data` addresses the inline root).
//!
//! An alias shadows a state var with the same first segment inside its
//! scope: an `AliasOrState` ref resolves as an alias ref when an enclosing
//! alias matches its first segment, otherwise as a state ref. Bodies without
//! a frame context (registry components, design-system variations) skip the
//! state/data checks — their refs resolve at the using frame, like tokens.

use crate::component::{Component, ComponentRegistry, Variation};
use crate::document::{
    Board, ClassDef, DesignSystem, Document, Frame, FrameData, Project, StateVar, ThemeRef,
};
use crate::node::{Node, NodePatch, NodeType, SelectOptions, StateLayer};
use crate::primitives::{
    GridRejectionReason, GridSpan, GridTrack, Layout, PrimitiveProps, Props, Spacing,
    StackPosition, Token, accepted_props, assign_grid_cells, is_geometry_prop,
};
use crate::prop_schema::{ScalarKind, TypeExpr};
use crate::style::Style;
use crate::theme::{Theme, ThemeSet, TokenError};
use crate::values::{
    EventRef, IrValue, Prop, RefScope, SchemaVersion, TokenRef, Viewport, classify_ref,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// What is wrong, as a stable category (asserted in tests, reported by
/// tooling). Every construction site picks the closest category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum IrErrorKind {
    /// `type` resolves to neither a primitive nor a registered component, or
    /// the resolution chain cycles.
    UnknownType,
    /// A prop name outside the accepting contract (instance/variation/patch
    /// props outside `props_schema`).
    UnknownProp,
    /// A required prop or field is absent (`a11y.label`, grid `columns`).
    MissingRequiredProp,
    /// An `@props.x` hole not declared in the enclosing `props_schema`.
    UndeclaredHole,
    /// A binding/ref value has the wrong shape or target kind.
    BadBinding,
    /// An event value is neither a Rhai fn name nor an `@events.x` hole.
    BadEventRef,
    /// An id is declared twice in one body (or one registry namespace).
    DuplicateId,
    /// An id-keyed or name-keyed reference points outside its body/scope.
    DanglingRef,
    /// An id-keyed patch contradicts its target (tag mismatch, out-of-schema
    /// props).
    BadPatch,
    /// A value's kind contradicts its declaration (state default vs kind,
    /// option value vs bound state kind, token group vs prop).
    TypeMismatch,
    /// `schema_version` is malformed or outside the supported major.
    BadVersion,
    /// A token ref or component ref does not resolve in the loaded context.
    UnresolvedRef,
    /// Structural envelope/data rule violated (source contract, parent
    /// context, non-finite floats, leaf children, ...).
    BadData,
    /// A state declaration or state-layer rule violated (kind vocabulary,
    /// undeclared state path, radio group exclusivity, interactive-only
    /// `states`).
    BadState,
}

/// How much a finding blocks acceptance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// Rejects the document: [`validate`] returns `Err` when one exists.
    Error,
    /// Reported but non-blocking: warnings alone yield `Ok(())`.
    Warning,
}

/// One validation finding: where it is, what category, how blocking, and the
/// human-readable reason.
///
/// `path` is the sequence of node ids from the root
/// (`["root", "main", "title"]`). Non-tree failures use the synthetic prefixes
/// documented on [`validate`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrError {
    /// Node ids from the root, or a synthetic prefix (`components/<id>`, ...).
    pub path: Vec<String>,
    /// Stable category of the finding.
    pub kind: IrErrorKind,
    /// Error (blocking) or Warning (non-blocking).
    pub severity: Severity,
    /// Human-readable reason, stable enough to assert in tests.
    pub message: String,
}

impl IrError {
    /// Build an Error-severity finding at `path`.
    pub fn new(path: &[String], kind: IrErrorKind, message: impl Into<String>) -> Self {
        IrError {
            path: path.to_vec(),
            kind,
            severity: Severity::Error,
            message: message.into(),
        }
    }

    /// Build a Warning-severity finding at `path`.
    pub fn warning(path: &[String], kind: IrErrorKind, message: impl Into<String>) -> Self {
        IrError {
            path: path.to_vec(),
            kind,
            severity: Severity::Warning,
            message: message.into(),
        }
    }

    /// One finding line: `severity path: [Kind] message`; warnings carry the
    /// distinct `warning` prefix. Shared by the CLI (`proto validate`) and the
    /// canvas GUI so both render findings identically.
    pub fn format_finding(&self) -> String {
        let location = if self.path.is_empty() {
            "[document]".to_string()
        } else {
            self.path.join("/")
        };
        let severity = match self.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
        };
        format!("{severity} {location}: [{:?}] {}", self.kind, self.message)
    }
}

impl fmt::Display for IrError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let location = if self.path.is_empty() {
            "[document]".to_string()
        } else {
            self.path.join("/")
        };
        match self.severity {
            Severity::Error => write!(f, "{}: [{:?}] {}", location, self.kind, self.message),
            Severity::Warning => {
                write!(
                    f,
                    "{}: [warning:{:?}] {}",
                    location, self.kind, self.message
                )
            }
        }
    }
}

impl std::error::Error for IrError {}

/// Origin of a project component: the registry file it was scanned from
/// (`components/custom_button.json`). Newtype over the path string so origin
/// tracking is typed at the API boundary; the display form is the plain path.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SourceId(pub String);

impl From<&str> for SourceId {
    fn from(s: &str) -> Self {
        SourceId(s.to_string())
    }
}

impl From<String> for SourceId {
    fn from(s: String) -> Self {
        SourceId(s)
    }
}

impl fmt::Display for SourceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Project-level component namespace: the `components_dir` of `project.json`,
/// scanned at import (docs/ir-project.md §6).
///
/// One registry file per `*.json`; ids are short and un-namespaced, so the scan
/// owns the project-wide uniqueness and the reserved-file rule.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct ProjectComponents {
    by_id: BTreeMap<String, Component>,
    origin: BTreeMap<String, SourceId>,
}

impl ProjectComponents {
    /// Empty namespace.
    pub fn new() -> Self {
        ProjectComponents::default()
    }

    /// Number of components in the namespace.
    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    /// True when no registry file contributed a component.
    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }

    /// Look a component up by id.
    pub fn get(&self, id: &str) -> Option<&Component> {
        self.by_id.get(id)
    }

    /// File the component came from (`components/custom_button.json`).
    pub fn origin_of(&self, id: &str) -> Option<&SourceId> {
        self.origin.get(id)
    }

    /// Scan one registry file of `components_dir`.
    ///
    /// `path` is the file path as declared in the workspace; it decides the
    /// `_` reserved-file rule and appears in duplicate-id errors. Returns the
    /// errors of this file: an id equal to a primitive name, an id already
    /// contributed by another file, or a malformed `props_schema` type
    /// expression (the docs/ir-components.md grammar). Errors leave the
    /// namespace unchanged (all-or-nothing per file).
    pub fn add_file(
        &mut self,
        path: &str,
        registry: &ComponentRegistry,
    ) -> Result<(), Vec<IrError>> {
        let file_name = path.rsplit('/').next().unwrap_or(path);
        if file_name.starts_with('_') {
            // Reserved system file: never scanned as user content.
            return Ok(());
        }

        let mut errors = Vec::new();
        let mut accepted: Vec<(String, Component)> = Vec::new();

        for (id, component) in &registry.components {
            if NodeType::try_from(id.as_str()).is_ok() {
                errors.push(IrError::new(
                    &["components".into(), id.clone()],
                    IrErrorKind::UnknownType,
                    format!("component id `{id}` collides with a primitive name"),
                ));
                continue;
            }
            if let Some(first) = self.origin.get(id) {
                errors.push(IrError::new(
                    &["components".into(), id.clone()],
                    IrErrorKind::DuplicateId,
                    format!("component id `{id}` is declared twice (`{first}` and `{path}`)"),
                ));
                continue;
            }
            // The props_schema grammar is a load error (Wave 3D1b B6).
            let mut malformed = false;
            for (name, expression) in &component.props_schema {
                if let Err(e) = TypeExpr::parse(expression) {
                    errors.push(IrError::new(
                        &[
                            "components".into(),
                            id.clone(),
                            "props_schema".into(),
                            name.clone(),
                        ],
                        IrErrorKind::BadData,
                        format!("prop `{name}` of `{id}`: {e}"),
                    ));
                    malformed = true;
                }
            }
            if malformed {
                continue;
            }
            accepted.push((id.clone(), component.clone()));
        }

        if !errors.is_empty() {
            return Err(errors);
        }
        for (id, component) in accepted {
            self.origin.insert(id.clone(), SourceId::from(path));
            self.by_id.insert(id, component);
        }
        Ok(())
    }

    /// Scan every registry document of a workspace batch, in the given order.
    ///
    /// A `Document` that is not a [`Document::ComponentRegistry`] is ignored (a
    /// frame-local `components` map is not part of the project namespace).
    pub fn add_document(&mut self, path: &str, document: &Document) -> Result<(), Vec<IrError>> {
        match document {
            Document::ComponentRegistry(registry) => self.add_file(path, registry),
            _ => Ok(()),
        }
    }
}

/// The validation context: the project component namespace plus, optionally,
/// the loaded theme documents for token resolution.
///
/// `themes: None` is the shape-check-only mode: token refs (`$...`) are
/// shape-checked at parse and never resolved. With `themes: Some`, the token
/// refs of a **frame** document resolve against the frame's own `theme` ref
/// through [`ThemeSet::resolve_token`] — frames are the only document kind
/// carrying a complete [`ThemeRef`] — and the frame's theme ref itself must
/// name a loaded `(name, mode)`. Component registries, design systems, boards
/// and projects carry no theme context of their own (a registry's tokens
/// resolve at the using frame), so their token refs stay shape-checked only.
#[derive(Debug, Default, Clone)]
pub struct ValidationContext {
    /// Project component namespace (resolution: local > project > primitives).
    pub components: ProjectComponents,
    /// Loaded theme documents; `None` disables token resolution.
    pub themes: Option<ThemeSet>,
}

/// Validate a document with the default context (no project namespace, no
/// themes).
///
/// Returns `Err(findings)` when at least one finding is Error-severity; the
/// `Err` vec carries ALL findings, warnings included. Warnings alone yield
/// `Ok(())`.
///
/// # Error paths
///
/// | where | path |
/// |---|---|
/// | a node of a frame | `["root", .., "<node id>"]` |
/// | a node inside a component body | `["components", "<component id>", "self", ..]` |
/// | a variation | `["components", "<component id>", "variations", "<variation id>"]` |
/// | a design-system entry | `["components", "<entry ref>"]` |
/// | a board placement | `["frames", "<placement id>"]` |
/// | a state var | `["state", "<path>"]` |
/// | frame data | `["data"]` |
/// | a frame state | `["states", "<name>", ..]` |
/// | a breakpoint | `["breakpoints", "<index>", ..]` |
/// | a class | `["classes", "<name>", ..]` |
/// | the document envelope (`schema_version`, `viewport`, theme ref, ...) | `[]` |
pub fn validate(document: &Document) -> Result<(), Vec<IrError>> {
    let findings = validate_in(document, &ValidationContext::default());
    if findings.iter().any(|f| f.severity == Severity::Error) {
        Err(findings)
    } else {
        Ok(())
    }
}

/// Validate a document with the given context, returning ALL findings (errors
/// and warnings, in walk order). Callers that need accept/reject semantics
/// filter on [`Severity`]: any Error-severity finding rejects the document;
/// warnings alone do not.
pub fn validate_in<'a>(document: &'a Document, ctx: &'a ValidationContext) -> Vec<IrError> {
    let mut errors = Vec::new();
    match document {
        Document::Project(project) => check_project(project, &mut errors),
        Document::Board(board) => check_board(board, &mut errors),
        Document::Frame(frame) => check_frame(frame, ctx, &mut errors),
        Document::DesignSystem(ds) => check_design_system(ds, ctx, &mut errors),
        Document::ComponentRegistry(registry) => check_registry(registry, ctx, &mut errors),
        Document::Theme(theme) => check_theme(theme, &mut errors),
    }
    errors
}

// ---------------------------------------------------------------------------
// Workspace validation (Wave 3D1b B5)
// ---------------------------------------------------------------------------

/// A loaded workspace: every document of a project directory, keyed by file
/// path (the path form the references use, e.g. `boards/main.json`).
///
/// A later wave's loader constructs this from a directory; validation itself
/// is pure — no I/O happens here.
#[derive(Debug, Default, Clone)]
pub struct Workspace {
    pub project: Option<Project>,
    pub boards: Vec<(String, Board)>,
    pub frames: Vec<(String, Frame)>,
    pub registries: Vec<(String, ComponentRegistry)>,
    pub design_system: Option<DesignSystem>,
    pub themes: Vec<Theme>,
}

/// Validate a whole workspace: every loaded document through [`validate_in`]
/// in one shared context (project components from the registries, themes
/// when loaded), then cross-document referential integrity. Returns ALL
/// findings; callers filter on [`Severity`] as with [`validate_in`].
///
/// Cross-document checks (unresolved structural refs are Error-severity
/// [`IrErrorKind::DanglingRef`]; design-system component refs stay Warning,
/// the 3D1a decision):
///
/// - `project.boards` paths exist among the loaded boards;
/// - every board placement's `frame` ref resolves to a loaded frame;
/// - `parent.project` (boards and the design system) matches the project id;
/// - `placement.state` names exist in the referenced frame's `states`;
/// - `placement.mode` overrides exist as loaded `(name, mode)` theme
///   documents (skipped when no themes are loaded);
/// - design-system `TokenSection.theme` refs resolve to a loaded theme
///   (skipped when no themes are loaded).
///
/// Cross-document finding paths use synthetic prefixes: `["project",
/// "boards", <path>]`, `["boards", <path>, "frames", <placement id>, ..]`,
/// `["boards", <path>, "parent"]`, `["design_system", ..]`. Per-document
/// findings keep their document-relative paths (see [`validate`]). Exact
/// duplicate findings (reported by both the namespace scan and the document
/// pass) are collapsed.
pub fn validate_workspace(ws: &Workspace) -> Vec<IrError> {
    let mut errors = Vec::new();

    // Project component namespace from the registries. Load errors (duplicate
    // ids, primitive collisions, malformed props_schema) are findings; each
    // file's update stays atomic inside `add_file`.
    let mut components = ProjectComponents::new();
    for (path, registry) in &ws.registries {
        if let Err(findings) = components.add_file(path, registry) {
            errors.extend(findings);
        }
    }

    // Themes: Some(ThemeSet) when loaded, None otherwise (shape-check-only
    // mode, like ValidationContext::themes).
    let themes = if ws.themes.is_empty() {
        None
    } else {
        match ThemeSet::new(&ws.themes) {
            Ok(set) => Some(set),
            Err(e) => {
                let kind = match &e {
                    TokenError::Duplicate { .. } | TokenError::DuplicateBase(_) => {
                        IrErrorKind::DuplicateId
                    }
                    TokenError::MissingBase { .. } => IrErrorKind::DanglingRef,
                    _ => IrErrorKind::BadData,
                };
                errors.push(IrError::new(&[], kind, format!("invalid theme set: {e}")));
                None
            }
        }
    };

    let ctx = ValidationContext { components, themes };

    // Every loaded document validates in the shared context.
    if let Some(project) = &ws.project {
        errors.extend(validate_in(&Document::Project(project.clone()), &ctx));
    }
    for (_, board) in &ws.boards {
        errors.extend(validate_in(&Document::Board(board.clone()), &ctx));
    }
    for (_, frame) in &ws.frames {
        errors.extend(validate_in(&Document::Frame(Box::new(frame.clone())), &ctx));
    }
    for (_, registry) in &ws.registries {
        errors.extend(validate_in(
            &Document::ComponentRegistry(registry.clone()),
            &ctx,
        ));
    }
    if let Some(ds) = &ws.design_system {
        errors.extend(validate_in(&Document::DesignSystem(ds.clone()), &ctx));
    }
    for theme in &ws.themes {
        errors.extend(validate_in(&Document::Theme(theme.clone()), &ctx));
    }

    // -- Cross-document referential integrity -----------------------------

    if let Some(project) = &ws.project {
        for board_path in &project.boards {
            if !ws.boards.iter().any(|(path, _)| path == board_path) {
                errors.push(IrError::new(
                    &[
                        "project".to_string(),
                        "boards".to_string(),
                        board_path.clone(),
                    ],
                    IrErrorKind::DanglingRef,
                    format!("project lists board `{board_path}`, which is not loaded"),
                ));
            }
        }
    }

    for (board_path, board) in &ws.boards {
        if let Some(project) = &ws.project
            && board.parent.project != project.meta.id
        {
            errors.push(IrError::new(
                &[
                    "boards".to_string(),
                    board_path.clone(),
                    "parent".to_string(),
                ],
                IrErrorKind::DanglingRef,
                format!(
                    "board `parent.project` is `{}`, but the loaded project id is `{}`",
                    board.parent.project, project.meta.id
                ),
            ));
        }
        for placement in &board.frames {
            let base = vec![
                "boards".to_string(),
                board_path.clone(),
                "frames".to_string(),
                placement.id.clone(),
            ];
            let Some((_, frame)) = ws.frames.iter().find(|(path, _)| path == &placement.frame)
            else {
                errors.push(IrError::new(
                    &base,
                    IrErrorKind::DanglingRef,
                    format!(
                        "placement `frame` ref `{}` does not resolve to a loaded frame",
                        placement.frame
                    ),
                ));
                continue;
            };
            if let Some(state) = &placement.state
                && !frame.states.contains_key(state)
            {
                let mut path = base.clone();
                path.push("state".to_string());
                errors.push(IrError::new(
                    &path,
                    IrErrorKind::DanglingRef,
                    format!(
                        "placement state `{state}` is not declared in the `states` of frame `{}`",
                        frame.id
                    ),
                ));
            }
            if let Some(mode) = &placement.mode
                && !ws.themes.is_empty()
            {
                let name = &frame.theme.name;
                if !ws.themes.iter().any(|t| &t.name == name && &t.mode == mode) {
                    let mut path = base.clone();
                    path.push("mode".to_string());
                    errors.push(IrError::new(
                        &path,
                        IrErrorKind::DanglingRef,
                        format!(
                            "placement mode override `{mode}` has no loaded theme document (`{name}`, `{mode}`)"
                        ),
                    ));
                }
            }
        }
    }

    if let Some(ds) = &ws.design_system {
        if let Some(project) = &ws.project
            && ds.parent.project != project.meta.id
        {
            errors.push(IrError::new(
                &["design_system".to_string(), "parent".to_string()],
                IrErrorKind::DanglingRef,
                format!(
                    "design-system `parent.project` is `{}`, but the loaded project id is `{}`",
                    ds.parent.project, project.meta.id
                ),
            ));
        }
        if !ws.themes.is_empty() {
            for (section_name, section) in
                [("palette", &ds.palette), ("typography", &ds.typography)]
            {
                if let Some(section) = section
                    && !ws.themes.iter().any(|t| t.name == section.theme)
                {
                    errors.push(IrError::new(
                        &[
                            "design_system".to_string(),
                            section_name.to_string(),
                            "theme".to_string(),
                        ],
                        IrErrorKind::DanglingRef,
                        format!(
                            "design-system {section_name} section theme `{}` is not loaded",
                            section.theme
                        ),
                    ));
                }
            }
        }
    }

    // A finding can be reported by both the namespace scan and the document
    // pass (e.g. a malformed props_schema, a primitive-colliding id);
    // collapse exact duplicates.
    let mut seen = BTreeSet::new();
    errors.retain(|e| seen.insert((e.path.clone(), e.kind, e.severity, e.message.clone())));

    errors
}

// ---------------------------------------------------------------------------
// Resolution
// ---------------------------------------------------------------------------

/// What a `type` string resolved to.
#[derive(Debug, Clone, Copy)]
enum Target<'a> {
    Primitive(NodeType),
    Component(&'a Component),
}

/// Resolution scope: the document's own components, then the project namespace,
/// then the closed vocabulary.
#[derive(Clone, Copy)]
struct Scope<'a> {
    local: &'a BTreeMap<String, Component>,
    project: &'a ProjectComponents,
}

impl<'a> Scope<'a> {
    fn resolve(&self, name: &str) -> Option<Target<'a>> {
        if let Some(component) = self.local.get(name) {
            return Some(Target::Component(component));
        }
        if let Some(component) = self.project.get(name) {
            return Some(Target::Component(component));
        }
        NodeType::try_from(name).ok().map(Target::Primitive)
    }

    /// Primitive contract a `type` ultimately carries: the primitive itself, or
    /// the primitive at the root of a (possibly nested) component.
    ///
    /// Returns the reason when the chain does not terminate on a primitive:
    /// unknown name or component cycle.
    fn contract(&self, name: &str) -> Result<NodeType, String> {
        let mut seen: Vec<String> = Vec::new();
        let mut current = name.to_string();
        loop {
            match self.resolve(&current) {
                Some(Target::Primitive(primitive)) => return Ok(primitive),
                Some(Target::Component(component)) => {
                    if seen.iter().any(|visited| visited == &current) {
                        seen.push(current);
                        return Err(format!("component cycle: {}", seen.join(" -> ")));
                    }
                    seen.push(current);
                    current = component.root.kind.clone();
                }
                None => {
                    return Err(format!(
                        "unknown node type `{current}`: not a primitive and not a registered component"
                    ));
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Event contracts (Wave 3D1b B3)
// ---------------------------------------------------------------------------

/// Per-primitive event contract (docs/ir-data-events.md §2): the event names
/// a primitive exposes, with their payload description. Primitives not
/// listed (`page`, `container`, `text`, `image`) expose no events; overlay's
/// `on_dismiss` carries no payload.
///
/// Consolidation note: this table follows the `state_names()` pattern and
/// could move to `NodeType` in src/node.rs later.
fn event_contract(kind: NodeType) -> &'static [(&'static str, &'static str)] {
    match kind {
        NodeType::Button => &[("on_press", "no payload")],
        NodeType::TextInput => &[("on_change", "text"), ("on_submit", "text")],
        NodeType::Slider => &[("on_change", "number")],
        NodeType::Select => &[("on_select", "value")],
        NodeType::Checkbox | NodeType::Switch => &[("on_change", "checked: bool")],
        NodeType::Radio => &[("on_change", "the radio's own value")],
        NodeType::Overlay => &[("on_dismiss", "no payload")],
        NodeType::Page | NodeType::Container | NodeType::Text | NodeType::Image => &[],
    }
}

// ---------------------------------------------------------------------------
// `@`-ref scope validation (Wave 3D1b B9/B10)
// ---------------------------------------------------------------------------

/// Where a scanned string sits. Decides which classifications are meaningful
/// in the position and wording of the findings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RefPos {
    /// `node.bindings` value.
    Binding,
    /// `node.events` value: a bare Rhai fn name or an `@events.x` hole.
    Event,
    /// `node.visible`.
    Visible,
    /// `repeat.over` (evaluated in the enclosing scope).
    RepeatOver,
    /// `options` ref form.
    OptionsRef,
    /// `options.over` (evaluated in the enclosing scope).
    OptionsOver,
    /// `options` value/label/disabled mapping (in the option alias scope).
    OptionsMapping(&'static str),
    /// Props strings (typed primitive props and component-map values);
    /// literals allowed.
    Prop,
    /// Style `IrValue` strings; literals allowed.
    Style,
    /// `a11y.label`; literals allowed.
    A11yLabel,
    /// Generic `IrValue` trees (state defaults, frame-state values, class
    /// styles, variation props, option item values); literals allowed.
    ValueTree,
}

impl RefPos {
    /// Whether the position requires a reference (literals are errors).
    fn is_ref_only(self) -> bool {
        matches!(
            self,
            RefPos::Binding
                | RefPos::Visible
                | RefPos::RepeatOver
                | RefPos::OptionsRef
                | RefPos::OptionsOver
                | RefPos::OptionsMapping(_)
        )
    }

    /// Noun phrase for error messages.
    fn what(self) -> String {
        match self {
            RefPos::Binding => "a binding value".to_string(),
            RefPos::Event => "an event value".to_string(),
            RefPos::Visible => "`visible`".to_string(),
            RefPos::RepeatOver => "`repeat.over`".to_string(),
            RefPos::OptionsRef => "`options`".to_string(),
            RefPos::OptionsOver => "`options.over`".to_string(),
            RefPos::OptionsMapping(field) => format!("`options.{field}`"),
            RefPos::Prop => "a prop value".to_string(),
            RefPos::Style => "a style value".to_string(),
            RefPos::A11yLabel => "`a11y.label`".to_string(),
            RefPos::ValueTree => "a value".to_string(),
        }
    }

    /// The requirement phrase for error messages (domain wording per
    /// position, docs/ir-data-events.md §1).
    fn requirement(self) -> &'static str {
        match self {
            RefPos::Binding => "must be a `@path` state ref",
            RefPos::Visible => "must be a `@path` state ref or `fn:name`",
            RefPos::RepeatOver | RefPos::OptionsRef | RefPos::OptionsOver => {
                "must be a `@path` data ref"
            }
            RefPos::OptionsMapping(_) => "must be a `@path` ref",
            _ => "must be a `@path` reference",
        }
    }
}

/// One enclosing repeat/select-option alias binding: the loop variable name
/// and the `over` ref it iterates (evaluated in the enclosing scope; `None`
/// for option aliases over inline `items`). Carrying the source ref lets the
/// `visible` bool check statically resolve alias refs into inline data.
struct AliasBinding {
    name: String,
    over: Option<String>,
}

/// The scope context a string is scanned in.
///
/// `state_vars: None` means there is NO frame context (registry component
/// bodies, design-system variations): state and data ref checks skip there,
/// like token resolution — those refs resolve at the using frame.
struct RefCtx<'a> {
    /// Enclosing component's `props_schema` (component bodies only).
    schema: Option<&'a BTreeMap<String, String>>,
    /// Enclosing component's `events` declaration (component bodies only).
    events_decl: Option<&'a BTreeMap<String, String>>,
    /// Frame state declarations; `None` = no frame context.
    state_vars: Option<&'a BTreeMap<String, StateVar>>,
    /// Frame data declaration.
    frame_data: Option<&'a FrameData>,
    /// Enclosing repeat/options aliases, outermost first.
    aliases: &'a [AliasBinding],
    /// Inside a select option template (`@option.*` scope).
    in_option_template: bool,
}

/// Uniform scope validation of one string (Wave 3D1b B9/B10). Every
/// string-bearing position funnels through here.
fn scan_ref(ctx: &RefCtx<'_>, s: &str, path: &[String], pos: RefPos, errors: &mut Vec<IrError>) {
    let classification = classify_ref(s);

    // A string that starts with `@` but is not a valid ref shape is always a
    // malformed reference, never a literal.
    if s.starts_with('@') && classification.is_none() {
        let kind = if pos == RefPos::Event {
            IrErrorKind::BadEventRef
        } else {
            IrErrorKind::BadBinding
        };
        errors.push(IrError::new(
            path,
            kind,
            format!("malformed `@` reference `{s}`: expected `@segment(.segment)*`"),
        ));
        return;
    }

    // Event values are their own world: a bare Rhai fn name or an `@events.x`
    // hole, nothing else.
    if pos == RefPos::Event {
        match classification {
            Some(RefScope::EventsHole) => check_events_hole(ctx, s, path, errors),
            None => {
                if !EventRef::is_valid(s) {
                    errors.push(IrError::new(
                        path,
                        IrErrorKind::BadEventRef,
                        format!(
                            "event value must be a Rhai fn name or an `@events.x` hole, found `{s}`"
                        ),
                    ));
                }
            }
            _ => errors.push(IrError::new(
                path,
                IrErrorKind::BadEventRef,
                format!("event value must be a Rhai fn name or an `@events.x` hole, found `{s}`"),
            )),
        }
        return;
    }

    match classification {
        None => {
            if pos.is_ref_only() {
                errors.push(IrError::new(
                    path,
                    IrErrorKind::BadBinding,
                    format!("{} {}, found `{s}`", pos.what(), pos.requirement()),
                ));
            }
            // Literal positions accept plain strings.
        }
        Some(RefScope::Token) => {
            if pos.is_ref_only() {
                errors.push(IrError::new(
                    path,
                    IrErrorKind::BadBinding,
                    format!(
                        "{} {}, found token ref `{s}`",
                        pos.what(),
                        pos.requirement()
                    ),
                ));
            }
            // Literal positions: token refs are collected and resolved by the
            // token pass, not here.
        }
        Some(RefScope::Fn) => match pos {
            RefPos::Visible => {
                // Shape already validated by classify_ref (FnRef rules).
            }
            RefPos::Prop | RefPos::Style | RefPos::A11yLabel | RefPos::ValueTree => {
                // The typed `validator` prop channel (FnName) and literal
                // positions; parse-checked there.
            }
            _ => errors.push(IrError::new(
                path,
                IrErrorKind::BadBinding,
                format!(
                    "{} {}, found fn ref `{s}` (fn refs belong to `visible` and typed validator props)",
                    pos.what(),
                    pos.requirement()
                ),
            )),
        },
        Some(RefScope::PropsHole) => {
            check_props_hole(ctx, s, path, errors);
            // Maintainer decision (Wave 8 review): `visible` must be
            // boolean. A `@props.x` visibility hole must be declared in
            // `props_schema` with type exactly `bool`.
            if pos == RefPos::Visible {
                check_visible_props_hole_type(ctx, s, path, errors);
            }
        }
        Some(RefScope::EventsHole) => check_events_hole(ctx, s, path, errors),
        Some(RefScope::DataRef) => {
            check_data_ref(ctx, s, path, errors);
            // `visible: "@data..."`: when the inline data statically proves
            // a non-boolean value, that is a TypeMismatch. Mock/api data
            // and unresolvable paths stay best-effort (runtime knowledge).
            if pos == RefPos::Visible {
                check_visible_data_ref_type(ctx, s, path, errors);
            }
        }
        Some(RefScope::OptionRef) => {
            if !ctx.in_option_template {
                errors.push(IrError::new(
                    path,
                    IrErrorKind::BadBinding,
                    format!("`@option.*` ref `{s}` is only valid inside a select option template"),
                ));
            }
        }
        Some(RefScope::AliasOrState) => {
            check_alias_or_state(ctx, s, path, errors);
            // `visible`: a direct declared state path must be a `bool` state
            // var; an alias ref is checked against inline data when the
            // source is statically known (best-effort otherwise).
            if pos == RefPos::Visible {
                check_visible_alias_or_state_type(ctx, s, path, errors);
            }
        }
    }
}

/// `@props.x` hole: only inside a component body, declared in `props_schema`.
fn check_props_hole(ctx: &RefCtx<'_>, s: &str, path: &[String], errors: &mut Vec<IrError>) {
    let name = &s["@props.".len()..];
    match ctx.schema {
        Some(schema) => {
            if !schema.contains_key(name) {
                errors.push(IrError::new(
                    path,
                    IrErrorKind::UndeclaredHole,
                    format!("`@props.{name}` is not declared in props_schema"),
                ));
            }
        }
        None => errors.push(IrError::new(
            path,
            IrErrorKind::BadBinding,
            format!("`@props.{name}` hole outside a component body: holes are only valid inside a component body and are filled by the instance"),
        )),
    }
}

/// `@events.x` hole: only inside a component body, declared in `events`.
fn check_events_hole(ctx: &RefCtx<'_>, s: &str, path: &[String], errors: &mut Vec<IrError>) {
    let name = &s["@events.".len()..];
    match ctx.events_decl {
        Some(decl) => {
            if !decl.contains_key(name) {
                errors.push(IrError::new(
                    path,
                    IrErrorKind::UndeclaredHole,
                    format!("`@events.{name}` is not declared in the component's `events`"),
                ));
            }
        }
        None => errors.push(IrError::new(
            path,
            IrErrorKind::BadBinding,
            format!("`@events.{name}` hole outside a component body: holes are only valid inside a component body and are filled by the instance"),
        )),
    }
}

/// `@data.<path>` ref: must match a declared frame data name. Bare `@data`
/// addresses the inline root (docs/ir-data-events.md §1). Only inline map
/// data is statically checkable; mock/api data and inline lists skip.
fn check_data_ref(ctx: &RefCtx<'_>, s: &str, path: &[String], errors: &mut Vec<IrError>) {
    // No frame context (registry bodies): skip, like tokens.
    if ctx.state_vars.is_none() {
        return;
    }
    let Some(data) = ctx.frame_data else {
        errors.push(IrError::new(
            path,
            IrErrorKind::BadBinding,
            format!("data ref `{s}` but the frame declares no `data`"),
        ));
        return;
    };
    let rest = &s["@data".len()..];
    if rest.is_empty() {
        // Bare `@data`: the root alias, valid whenever data is declared.
        return;
    }
    let name = &rest[1..]; // after "@data."
    let first = name.split('.').next().unwrap_or(name);
    if data.source == "inline"
        && let Some(IrValue::Map(entries)) = &data.value
        && !entries.contains_key(first)
    {
        let declared = entries.keys().cloned().collect::<Vec<_>>().join(", ");
        errors.push(IrError::new(
            path,
            IrErrorKind::BadBinding,
            format!("data ref `@data.{first}` is not a declared data name (inline data holds: {declared})"),
        ));
    }
}

/// Alias-or-state ref: an enclosing alias matching the first segment wins
/// (shadowing state vars); otherwise the full path must be a declared frame
/// state path. No frame context: skip.
fn check_alias_or_state(ctx: &RefCtx<'_>, s: &str, path: &[String], errors: &mut Vec<IrError>) {
    let path_str = &s[1..]; // after '@'; non-empty (classify_ref guaranteed)
    let first = path_str.split('.').next().unwrap_or(path_str);
    if ctx.aliases.iter().any(|alias| alias.name == first) {
        // Alias ref: field access on the repeated item, not statically
        // checkable here (the `visible` bool check resolves inline sources
        // separately).
        return;
    }
    let Some(state_vars) = ctx.state_vars else {
        return;
    };
    if !state_vars.contains_key(path_str) {
        let aliases = if ctx.aliases.is_empty() {
            "none".to_string()
        } else {
            ctx.aliases
                .iter()
                .map(|a| a.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        };
        errors.push(IrError::new(
            path,
            IrErrorKind::BadBinding,
            format!(
                "ref `@{path_str}` matches no enclosing repeat/options alias ({aliases}) and is not a declared state path"
            ),
        ));
    }
}

/// `visible` bool check for an alias-or-state ref (maintainer decision,
/// Wave 8 review: non-boolean `visible` is a validation error).
///
/// - A direct declared state path must name a `bool` state var.
/// - An alias ref is checked against the inline data when the alias's
///   `over` source is a direct `@data.*` ref into statically known inline
///   data. Anything else (mock/api data, alias-chained `over` refs,
///   `@props` sources, unresolvable paths, option aliases over inline
///   `items`) is **best-effort**: its type is only known at runtime and is
///   never rejected here. Items missing the field are likewise skipped —
///   only a *present* non-boolean value is a proven violation.
fn check_visible_alias_or_state_type(
    ctx: &RefCtx<'_>,
    s: &str,
    path: &[String],
    errors: &mut Vec<IrError>,
) {
    let path_str = &s[1..];
    let first = path_str.split('.').next().unwrap_or(path_str);
    let trailing = &path_str[first.len()..];

    // Innermost alias wins (same shadowing rule as evaluation).
    if let Some(alias) = ctx.aliases.iter().rev().find(|a| a.name == first) {
        check_visible_alias_type(ctx, alias, trailing, s, path, errors);
        return;
    }

    // Direct state path: the declaration check above already reported an
    // undeclared path; here only the kind is checked.
    let Some(state_vars) = ctx.state_vars else {
        return;
    };
    let Some(var) = state_vars.get(path_str) else {
        return;
    };
    if var.kind != "bool" {
        errors.push(IrError::new(
            path,
            IrErrorKind::TypeMismatch,
            format!(
                "`visible` ref `@{path_str}` must reference a `bool` state var, found kind `{}`",
                var.kind
            ),
        ));
    }
}

/// `visible` bool check for a `@props.x` hole: the `props_schema` declaration
/// must be exactly `bool`. Undeclared holes keep the existing
/// `UndeclaredHole` error from `check_props_hole`; malformed type
/// expressions are reported by the props_schema pass and skipped here.
fn check_visible_props_hole_type(
    ctx: &RefCtx<'_>,
    s: &str,
    path: &[String],
    errors: &mut Vec<IrError>,
) {
    let name = &s["@props.".len()..];
    let Some(schema) = ctx.schema else {
        return;
    };
    let Some(expr) = schema.get(name) else {
        return;
    };
    let Ok(type_expr) = TypeExpr::parse(expr) else {
        return;
    };
    if !matches!(type_expr, TypeExpr::Scalar(ScalarKind::Bool)) {
        errors.push(IrError::new(
            path,
            IrErrorKind::TypeMismatch,
            format!(
                "`visible` hole `@props.{name}` must be declared as `bool` in props_schema, found `{expr}`"
            ),
        ));
    }
}

/// `visible` bool check for a `@data` ref: when the frame declares inline
/// data and the ref resolves statically, a present non-boolean value is a
/// TypeMismatch. Mock/api data and unresolvable paths stay best-effort.
fn check_visible_data_ref_type(
    ctx: &RefCtx<'_>,
    s: &str,
    path: &[String],
    errors: &mut Vec<IrError>,
) {
    let rest = &s["@".len()..];
    let segments: Vec<&str> = if rest == "data" {
        Vec::new()
    } else {
        rest["data.".len()..].split('.').collect()
    };
    let Some(value) = resolve_inline_data(ctx.frame_data, &segments) else {
        return; // best-effort boundary: mock/api or unresolvable
    };
    if !matches!(value, IrValue::Bool(_)) {
        errors.push(IrError::new(
            path,
            IrErrorKind::TypeMismatch,
            format!("`visible` ref `{s}` resolves to a non-boolean value in the inline data"),
        ));
    }
}

/// `visible` bool check for one repeat/options alias ref: resolve the
/// alias's `over` source in the inline data when it is a direct `@data.*`
/// (or bare `@data`) ref; then check the trailing field path across all
/// items. Only a *present* non-boolean value is an error; items that cannot
/// be walked (missing field, non-record item) are skipped as best-effort.
fn check_visible_alias_type(
    ctx: &RefCtx<'_>,
    alias: &AliasBinding,
    trailing: &str,
    s: &str,
    path: &[String],
    errors: &mut Vec<IrError>,
) {
    let Some(over) = alias.over.as_deref() else {
        return; // option alias over inline items: runtime-only
    };
    let segments: Vec<&str> = if over == "@data" {
        Vec::new()
    } else if let Some(rest) = over.strip_prefix("@data.") {
        rest.split('.').collect()
    } else {
        return; // alias-chained, @props or other source: best-effort
    };
    let Some(IrValue::List(items)) = resolve_inline_data(ctx.frame_data, &segments) else {
        return; // non-list source or unresolvable: best-effort
    };
    let field_segments: Vec<&str> = trailing
        .trim_start_matches('.')
        .split('.')
        .filter(|seg| !seg.is_empty())
        .collect();
    for (index, item) in items.iter().enumerate() {
        let value = if field_segments.is_empty() {
            Some(item)
        } else {
            walk_value_path(item, &field_segments)
        };
        let Some(value) = value else {
            continue; // missing field / non-record item: best-effort
        };
        if !matches!(value, IrValue::Bool(_)) {
            errors.push(IrError::new(
                path,
                IrErrorKind::TypeMismatch,
                format!(
                    "`visible` ref `{s}` is not boolean in the inline data (item {index} is {})",
                    value_shape(value)
                ),
            ));
            return;
        }
    }
}

/// Resolve a `@data` path against the frame's inline data value. `None`
/// when the source is not inline or the path does not resolve.
fn resolve_inline_data<'v>(
    frame_data: Option<&'v FrameData>,
    segments: &[&str],
) -> Option<&'v IrValue> {
    let data = frame_data?;
    if data.source != "inline" {
        return None;
    }
    let mut value = data.value.as_ref()?;
    for segment in segments {
        value = match value {
            IrValue::Map(map) => map.get(*segment)?,
            IrValue::List(list) => list.get(segment.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(value)
}

/// Walk `segments` through maps (field names) and lists (numeric indices).
fn walk_value_path<'v>(mut value: &'v IrValue, segments: &[&str]) -> Option<&'v IrValue> {
    for segment in segments {
        value = match value {
            IrValue::Map(map) => map.get(*segment)?,
            IrValue::List(list) => list.get(segment.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(value)
}

/// Scan every string of an `IrValue` tree (maps and lists recurse).
fn scan_value_strings(
    value: &IrValue,
    path: &[String],
    pos: RefPos,
    ctx: &RefCtx<'_>,
    errors: &mut Vec<IrError>,
) {
    match value {
        IrValue::Str(s) => scan_ref(ctx, s, path, pos, errors),
        IrValue::Map(entries) => {
            for nested in entries.values() {
                scan_value_strings(nested, path, pos, ctx, errors);
            }
        }
        IrValue::List(items) => {
            for nested in items {
                scan_value_strings(nested, path, pos, ctx, errors);
            }
        }
        _ => {}
    }
}

/// Scan every string of a style's values.
fn scan_style_strings(
    style: &Style,
    path: &[String],
    pos: RefPos,
    ctx: &RefCtx<'_>,
    errors: &mut Vec<IrError>,
) {
    for value in style_values(style) {
        scan_value_strings(value, path, pos, ctx, errors);
    }
}

// ---------------------------------------------------------------------------
// Document checks
// ---------------------------------------------------------------------------

fn check_project(project: &Project, errors: &mut Vec<IrError>) {
    check_schema_version(&project.schema_version, &[], errors);
    if let Some(dir) = &project.components_dir
        && dir.trim().is_empty()
    {
        errors.push(IrError::new(
            &[],
            IrErrorKind::BadData,
            "`components_dir` must name the project component directory when present",
        ));
    }
    if project.boards.is_empty() {
        errors.push(IrError::new(
            &[],
            IrErrorKind::BadData,
            "`boards` must list at least one board document",
        ));
    }
    if project.meta.id.trim().is_empty() {
        errors.push(IrError::new(
            &[],
            IrErrorKind::BadData,
            "`meta.id` must not be empty",
        ));
    }
}

fn check_board(board: &Board, errors: &mut Vec<IrError>) {
    if let Some(version) = &board.schema_version {
        check_schema_version(version, &[], errors);
    }
    if let Some(layout) = &board.layout
        && layout != "absolute"
    {
        errors.push(IrError::new(
            &[],
            IrErrorKind::BadData,
            format!("board `layout` is `{layout}`, only `absolute` is supported"),
        ));
    }

    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for placement in &board.frames {
        let path = vec!["frames".to_string(), placement.id.clone()];
        if !seen.insert(placement.id.as_str()) {
            errors.push(IrError::new(
                &path,
                IrErrorKind::DuplicateId,
                "placement id is repeated in the board",
            ));
        }
        if placement.frame.trim().is_empty() {
            errors.push(IrError::new(
                &path,
                IrErrorKind::BadData,
                "placement needs a `frame` reference",
            ));
        }
        if let Some(viewport) = &placement.viewport {
            check_viewport(viewport, &path, errors);
        }
    }
}

/// The frame-level context a frame-local component body is validated with:
/// the using frame's state declarations, classes, data and theme resolution.
#[derive(Clone, Copy)]
struct FrameCtx<'a> {
    state_vars: &'a BTreeMap<String, StateVar>,
    classes: &'a BTreeMap<String, ClassDef>,
    frame_data: Option<&'a FrameData>,
    themes: Option<(&'a ThemeSet, &'a ThemeRef)>,
}

/// The DTCG `$type` set documented in docs/ir-styles.md §3's mapping table.
/// Whether further DTCG types (e.g. `fontStyle`, `transition` sub-types) are
/// accepted is a docs gap; the documented set is enforced here.
const DTCG_TYPES: &[&str] = &[
    "color",
    "dimension",
    "fontFamily",
    "fontWeight",
    "number",
    "duration",
    "cubicBezier",
    "strokeStyle",
    "border",
    "shadow",
    "gradient",
    "typography",
    "transition",
];

/// Group/token name rule: non-empty, `[A-Za-z0-9_-]` segments (the same
/// segment rule the reference newtypes use).
fn is_valid_name_segment(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Theme document structural validation (Wave 3D1b): group and token names
/// non-empty and segment-valid, `$type` values against the documented DTCG
/// set, alias-shaped `$value` strings well-formed, `extends` non-empty when
/// present. Target resolution of `extends` and token refs is
/// [`ThemeSet::new`]/[`ThemeSet::resolve_token`]'s job at workspace level.
fn check_theme(theme: &Theme, errors: &mut Vec<IrError>) {
    if let Some(version) = &theme.schema_version {
        check_schema_version(version, &[], errors);
    }
    if let Some(extends) = &theme.extends
        && extends.trim().is_empty()
    {
        errors.push(IrError::new(
            &[],
            IrErrorKind::BadData,
            "`extends` must not be empty when present",
        ));
    }
    for (group_name, group) in &theme.groups {
        let group_path = vec!["groups".to_string(), group_name.clone()];
        if !is_valid_name_segment(group_name) {
            errors.push(IrError::new(
                &group_path,
                IrErrorKind::BadData,
                format!("token group name `{group_name}` must be non-empty and use only letters, digits, `_` and `-`"),
            ));
        }
        if let Some(type_) = &group.type_
            && !DTCG_TYPES.contains(&type_.as_str())
        {
            errors.push(IrError::new(
                &group_path,
                IrErrorKind::BadData,
                format!(
                    "group `{group_name}` has unknown `$type` `{type_}` (documented DTCG types: {})",
                    DTCG_TYPES.join(", ")
                ),
            ));
        }
        for (token_name, leaf) in &group.tokens {
            let mut path = group_path.clone();
            path.push(token_name.clone());
            if !is_valid_name_segment(token_name) {
                errors.push(IrError::new(
                    &path,
                    IrErrorKind::BadData,
                    format!("token name `{token_name}` must be non-empty and use only letters, digits, `_` and `-`"),
                ));
            }
            if let Some(type_) = &leaf.type_
                && !DTCG_TYPES.contains(&type_.as_str())
            {
                errors.push(IrError::new(
                    &path,
                    IrErrorKind::BadData,
                    format!(
                        "token `{group_name}.{token_name}` has unknown `$type` `{type_}` (documented DTCG types: {})",
                        DTCG_TYPES.join(", ")
                    ),
                ));
            }
            // Alias-shaped `$value` strings must be well-formed
            // `{group.name}` (exactly two segments, the typed subset).
            if let IrValue::Str(s) = &leaf.value {
                let starts = s.starts_with('{');
                let ends = s.ends_with('}');
                if starts || ends {
                    let well_formed = starts && ends && s.len() > 2 && {
                        let inner = &s[1..s.len() - 1];
                        TokenRef::is_valid(&format!("${inner}"))
                            && inner.split_once('.').is_some_and(|(g, t)| {
                                !g.is_empty() && !t.is_empty() && !t.contains('.')
                            })
                    };
                    if !well_formed {
                        errors.push(IrError::new(
                            &path,
                            IrErrorKind::BadData,
                            format!(
                                "malformed alias `$value` `{s}`: expected `{{group.name}}` with exactly two segments"
                            ),
                        ));
                    }
                }
            }
        }
    }
}

fn check_frame<'a>(frame: &'a Frame, ctx: &'a ValidationContext, errors: &mut Vec<IrError>) {
    if let Some(version) = &frame.schema_version {
        check_schema_version(version, &[], errors);
    }
    check_viewport(&frame.viewport, &[], errors);
    check_component_ids(&frame.components, errors);

    let themes = ctx.themes.as_ref().map(|set| (set, &frame.theme));
    check_frame_data(&frame.data, themes, errors);
    check_state_vars(&frame.state, frame.data.as_ref(), themes, errors);
    check_frame_states(frame, themes, errors);
    check_classes(frame, themes, errors);
    if let Some((set, theme_ref)) = themes
        && let Err(e) = set.document(theme_ref)
    {
        errors.push(IrError::new(
            &[],
            IrErrorKind::UnresolvedRef,
            format!(
                "frame theme `{}` mode `{}` is not loaded: {e}",
                theme_ref.name, theme_ref.mode
            ),
        ));
    }

    let scope = Scope {
        local: &frame.components,
        project: &ctx.components,
    };
    let frame_ctx = FrameCtx {
        state_vars: &frame.state,
        classes: &frame.classes,
        frame_data: frame.data.as_ref(),
        themes,
    };
    for (id, component) in &frame.components {
        check_component_body(id, component, &scope, Some(frame_ctx), errors);
    }

    let mut walker = Walker {
        scope,
        schema: None,
        events_decl: None,
        state_vars: Some(&frame.state),
        frame_data: frame.data.as_ref(),
        classes: Some(&frame.classes),
        themes,
        aliases: Vec::new(),
        in_option_template: false,
        ids: BTreeMap::new(),
        id_refs: Vec::new(),
        patches: Vec::new(),
        radios: Vec::new(),
        errors,
    };
    walker.walk_node(&frame.root, &mut Vec::new(), ParentCtx::Root);
    walker.finish_body();

    // Frame-level id-keyed patch maps resolve against the root body (the same
    // body rule as node state layers).
    for (class_name, class) in &frame.classes {
        for (state_name, layer) in &class.states {
            if let StateLayer::Full { nodes, .. } = layer {
                for (target, patch) in nodes {
                    let path = vec![
                        "classes".to_string(),
                        class_name.clone(),
                        "states".to_string(),
                        state_name.clone(),
                        "nodes".to_string(),
                        target.clone(),
                    ];
                    walker.verify_patch(target, patch, &path);
                }
            }
        }
    }
    for (state_name, state) in &frame.states {
        for (target, patch) in &state.overrides {
            let path = vec![
                "states".to_string(),
                state_name.clone(),
                "overrides".to_string(),
                target.clone(),
            ];
            walker.verify_patch(target, patch, &path);
        }
    }
    for (index, breakpoint) in frame.breakpoints.iter().enumerate() {
        for (target, patch) in &breakpoint.overrides {
            let path = vec![
                "breakpoints".to_string(),
                index.to_string(),
                "overrides".to_string(),
                target.clone(),
            ];
            walker.verify_patch(target, patch, &path);
        }
    }
}

fn check_registry<'a>(
    registry: &'a ComponentRegistry,
    ctx: &'a ValidationContext,
    errors: &mut Vec<IrError>,
) {
    if let Some(version) = &registry.schema_version {
        check_schema_version(version, &[], errors);
    }
    check_component_ids(&registry.components, errors);

    let scope = Scope {
        local: &registry.components,
        project: &ctx.components,
    };
    for (id, component) in &registry.components {
        // A registry carries no theme context of its own: token refs inside
        // its bodies resolve at the using frame.
        check_component_body(id, component, &scope, None, errors);
    }
}

fn check_design_system(ds: &DesignSystem, ctx: &ValidationContext, errors: &mut Vec<IrError>) {
    if let Some(version) = &ds.schema_version {
        check_schema_version(version, &[], errors);
    }
    let empty = BTreeMap::new();
    let scope = Scope {
        local: &empty,
        project: &ctx.components,
    };
    for entry in &ds.components {
        let path = vec!["components".to_string(), entry.referenced.clone()];
        match scope.resolve(&entry.referenced) {
            Some(Target::Component(component)) => {
                // Design-system variations carry no frame context and are
                // not a component body.
                let ref_ctx = RefCtx {
                    schema: None,
                    events_decl: None,
                    state_vars: None,
                    frame_data: None,
                    aliases: &[],
                    in_option_template: false,
                };
                check_variations(
                    &entry.variations,
                    &component.props_schema,
                    &entry.referenced,
                    &path,
                    None,
                    &ref_ctx,
                    errors,
                );
            }
            // Primitives are declared by the design system page itself.
            Some(Target::Primitive(_)) => {}
            // Approved decision: an unresolved component ref is a Warning, not
            // a silent skip and not a hard error (docs/ir-project.md §7 owns
            // the page-level pass).
            None => errors.push(IrError::warning(
                &path,
                IrErrorKind::UnresolvedRef,
                format!(
                    "design-system entry ref `{}` does not resolve to a registered component or primitive; left to the design-system page pass (docs/ir-project.md §7)",
                    entry.referenced
                ),
            )),
        }
    }
}

fn check_component_ids(components: &BTreeMap<String, Component>, errors: &mut Vec<IrError>) {
    for id in components.keys() {
        if NodeType::try_from(id.as_str()).is_ok() {
            errors.push(IrError::new(
                &["components".to_string(), id.clone()],
                IrErrorKind::UnknownType,
                format!("component id `{id}` collides with a primitive name"),
            ));
        }
    }
}

fn check_component_body<'a>(
    id: &str,
    component: &'a Component,
    scope: &Scope<'a>,
    frame: Option<FrameCtx<'a>>,
    errors: &mut Vec<IrError>,
) {
    let mut prefix = vec!["components".to_string(), id.to_string()];

    // The props_schema grammar is checked here too (frame-local components
    // and directly validated registries never go through
    // `ProjectComponents::add_file`).
    for (name, expression) in &component.props_schema {
        if let Err(e) = TypeExpr::parse(expression) {
            let mut path = prefix.clone();
            path.push("props_schema".to_string());
            path.push(name.clone());
            errors.push(IrError::new(
                &path,
                IrErrorKind::BadData,
                format!("prop `{name}` of `{id}`: {e}"),
            ));
        }
    }

    // The events declaration is structural: non-empty names and one-line
    // payload descriptions.
    for (name, description) in &component.events {
        let mut path = prefix.clone();
        path.push("events".to_string());
        path.push(name.clone());
        if name.trim().is_empty() {
            errors.push(IrError::new(
                &path,
                IrErrorKind::BadData,
                format!("component `{id}` declares an empty event name"),
            ));
        }
        if description.trim().is_empty() {
            errors.push(IrError::new(
                &path,
                IrErrorKind::BadData,
                format!("event `{name}` of `{id}` needs a one-line payload description"),
            ));
        }
    }

    // Variation props are not the component body: holes there are errors,
    // state/data refs resolve against the using frame when there is one.
    let variation_ctx = RefCtx {
        schema: None,
        events_decl: None,
        state_vars: frame.map(|f| f.state_vars),
        frame_data: frame.and_then(|f| f.frame_data),
        aliases: &[],
        in_option_template: false,
    };
    check_variations(
        &component.variations,
        &component.props_schema,
        id,
        &prefix,
        frame.and_then(|f| f.themes),
        &variation_ctx,
        errors,
    );

    let mut walker = Walker {
        scope: Scope {
            local: scope.local,
            project: scope.project,
        },
        schema: Some(&component.props_schema),
        events_decl: Some(&component.events),
        state_vars: frame.map(|f| f.state_vars),
        frame_data: frame.and_then(|f| f.frame_data),
        classes: frame.map(|f| f.classes),
        themes: frame.and_then(|f| f.themes),
        aliases: Vec::new(),
        in_option_template: false,
        ids: BTreeMap::new(),
        id_refs: Vec::new(),
        patches: Vec::new(),
        radios: Vec::new(),
        errors,
    };

    walker.walk_node(&component.root, &mut prefix, ParentCtx::Root);
    walker.finish_body();
}

fn check_variations(
    variations: &BTreeMap<String, Variation>,
    schema: &BTreeMap<String, String>,
    component_id: &str,
    prefix: &[String],
    themes: Option<(&ThemeSet, &ThemeRef)>,
    ref_ctx: &RefCtx<'_>,
    errors: &mut Vec<IrError>,
) {
    for (variation_id, variation) in variations {
        let mut path = prefix.to_vec();
        path.push("variations".to_string());
        path.push(variation_id.clone());
        for (name, value) in &variation.props {
            match schema.get(name) {
                None => {
                    errors.push(IrError::new(
                        &path,
                        IrErrorKind::UnknownProp,
                        format!(
                            "variation sets `{name}`, which is not declared in the props_schema of `{component_id}`"
                        ),
                    ));
                }
                Some(expression) => {
                    // Type-check against the parsed expression (Wave 3D1b
                    // B6). Malformed expressions are reported at the body
                    // scan / registry load, not duplicated here.
                    if let Ok(expr) = TypeExpr::parse(expression)
                        && let Err(message) = expr.check_value(value)
                    {
                        errors.push(IrError::new(
                            &path,
                            IrErrorKind::TypeMismatch,
                            format!(
                                "variation prop `{name}` of `{component_id}`: {message} (expected {})",
                                expr.describe()
                            ),
                        ));
                    }
                }
            }
        }
        for value in variation.props.values() {
            check_finite_value(value, &path, errors);
            let mut refs = BTreeSet::new();
            token_refs_in_value(value, &mut refs);
            resolve_token_refs(themes, &refs, &path, errors);
            scan_value_strings(value, &path, RefPos::ValueTree, ref_ctx, errors);
        }
    }
}

// ---------------------------------------------------------------------------
// Schema version gate and viewport
// ---------------------------------------------------------------------------

/// The schema version this crate implements. A later wave adds the
/// `VersionedIr` migration skeleton in a new module and references this
/// constant as the migration target; it lives here next to the gate that
/// enforces it.
pub const CURRENT_SCHEMA_VERSION: &str = "1.0.0";

/// Semver shape plus the major-version gate: majors newer than
/// [`CURRENT_SCHEMA_VERSION`] are rejected (unknown future contract), majors
/// older are rejected with a "no migration path registered yet" message (the
/// migration skeleton lands in a later wave), and minor/patch differences
/// within the supported major are additive and accepted.
fn check_schema_version(version: &SchemaVersion, path: &[String], errors: &mut Vec<IrError>) {
    let Some((major, minor, patch)) = version.semver() else {
        errors.push(IrError::new(
            path,
            IrErrorKind::BadVersion,
            format!(
                "`schema_version` must be semver (major.minor.patch), found `{}`",
                version.0
            ),
        ));
        return;
    };
    let (current_major, _, _) = SchemaVersion(CURRENT_SCHEMA_VERSION.to_string())
        .semver()
        .expect("CURRENT_SCHEMA_VERSION is semver");
    if major > current_major {
        errors.push(IrError::new(
            path,
            IrErrorKind::BadVersion,
            format!(
                "`schema_version` {major}.{minor}.{patch} is newer than the supported major {current_major} (this crate implements {CURRENT_SCHEMA_VERSION})"
            ),
        ));
    } else if major < current_major {
        errors.push(IrError::new(
            path,
            IrErrorKind::BadVersion,
            format!(
                "`schema_version` {major}.{minor}.{patch} is older than the supported major {current_major}: no migration path registered yet"
            ),
        ));
    }
}

fn check_viewport(viewport: &Viewport, path: &[String], errors: &mut Vec<IrError>) {
    // Preset names are parse-enforced (ViewportPreset is a closed enum); only
    // the explicit size needs a structural check here.
    if let Viewport::Size { width, height } = viewport
        && (*width == 0 || *height == 0)
    {
        errors.push(IrError::new(
            path,
            IrErrorKind::BadData,
            "viewport size must be non-zero",
        ));
    }
}

// ---------------------------------------------------------------------------
// Frame envelope checks
// ---------------------------------------------------------------------------

/// `data.source` enforces the documented combinations (docs/ir-data-events.md
/// §1): `inline`+`value`, `mock`+`fixtures`, `api`+`endpoint`. `schema` is
/// documented with `mock` only; whether it applies to the other sources is a
/// docs gap, so it is not enforced here.
fn check_frame_data(
    data: &Option<FrameData>,
    themes: Option<(&ThemeSet, &ThemeRef)>,
    errors: &mut Vec<IrError>,
) {
    let Some(data) = data else {
        return;
    };
    let path = vec!["data".to_string()];
    match data.source.as_str() {
        "inline" => {
            if data.value.is_none() {
                errors.push(IrError::new(
                    &path,
                    IrErrorKind::BadData,
                    "`data.source` is `inline` but `data.value` is missing",
                ));
            }
            if data.fixtures.is_some() {
                errors.push(IrError::new(
                    &path,
                    IrErrorKind::BadData,
                    "`data.source` is `inline`: `fixtures` belongs to `mock`",
                ));
            }
            if data.endpoint.is_some() {
                errors.push(IrError::new(
                    &path,
                    IrErrorKind::BadData,
                    "`data.source` is `inline`: `endpoint` belongs to `api`",
                ));
            }
        }
        "mock" => {
            if data.fixtures.is_none() {
                errors.push(IrError::new(
                    &path,
                    IrErrorKind::BadData,
                    "`data.source` is `mock` but `data.fixtures` is missing",
                ));
            }
            if data.value.is_some() {
                errors.push(IrError::new(
                    &path,
                    IrErrorKind::BadData,
                    "`data.source` is `mock`: `value` belongs to `inline`",
                ));
            }
            if data.endpoint.is_some() {
                errors.push(IrError::new(
                    &path,
                    IrErrorKind::BadData,
                    "`data.source` is `mock`: `endpoint` belongs to `api`",
                ));
            }
        }
        "api" => {
            if data.endpoint.is_none() {
                errors.push(IrError::new(
                    &path,
                    IrErrorKind::BadData,
                    "`data.source` is `api` but `data.endpoint` is missing",
                ));
            }
            if data.value.is_some() {
                errors.push(IrError::new(
                    &path,
                    IrErrorKind::BadData,
                    "`data.source` is `api`: `value` belongs to `inline`",
                ));
            }
            if data.fixtures.is_some() {
                errors.push(IrError::new(
                    &path,
                    IrErrorKind::BadData,
                    "`data.source` is `api`: `fixtures` belongs to `mock`",
                ));
            }
        }
        other => {
            errors.push(IrError::new(
                &path,
                IrErrorKind::BadData,
                format!("unknown `data.source` `{other}` (valid: inline, mock, api)"),
            ));
        }
    }
    if let Some(value) = &data.value {
        check_finite_value(value, &path, errors);
        let mut refs = BTreeSet::new();
        token_refs_in_value(value, &mut refs);
        resolve_token_refs(themes, &refs, &path, errors);
    }
}

/// Documented state-var kind vocabulary: the scalar names `string`, `number`,
/// `bool` (docs/ir-components.md — "the same vocabulary as state vars").
/// Whether `enum(...)`/`list<{...}>` type expressions are valid state kinds is
/// an open product question, recorded in docs/ir-data-events.md §1; they are
/// rejected here until that decision lands.
const STATE_VAR_KINDS: &[&str] = &["string", "number", "bool"];

fn check_state_vars(
    state: &BTreeMap<String, StateVar>,
    frame_data: Option<&FrameData>,
    themes: Option<(&ThemeSet, &ThemeRef)>,
    errors: &mut Vec<IrError>,
) {
    let ref_ctx = RefCtx {
        schema: None,
        events_decl: None,
        state_vars: Some(state),
        frame_data,
        aliases: &[],
        in_option_template: false,
    };
    for (name, var) in state {
        let path = vec!["state".to_string(), name.clone()];
        if !STATE_VAR_KINDS.contains(&var.kind.as_str()) {
            errors.push(IrError::new(
                &path,
                IrErrorKind::BadState,
                format!(
                    "state var `{name}` has unknown kind `{}` (valid: {})",
                    var.kind,
                    STATE_VAR_KINDS.join(", ")
                ),
            ));
        } else if !value_matches_kind(&var.default, &var.kind) {
            errors.push(IrError::new(
                &path,
                IrErrorKind::TypeMismatch,
                format!(
                    "state var `{name}` declares kind `{}` but its default is {}",
                    var.kind,
                    value_shape(&var.default)
                ),
            ));
        }
        check_finite_value(&var.default, &path, errors);
        let mut refs = BTreeSet::new();
        token_refs_in_value(&var.default, &mut refs);
        resolve_token_refs(themes, &refs, &path, errors);
        scan_value_strings(&var.default, &path, RefPos::ValueTree, &ref_ctx, errors);
    }
}

/// Frame states set only state paths the frame declares, and their values are
/// value-checked like any other `IrValue` tree.
fn check_frame_states(
    frame: &Frame,
    themes: Option<(&ThemeSet, &ThemeRef)>,
    errors: &mut Vec<IrError>,
) {
    let ref_ctx = RefCtx {
        schema: None,
        events_decl: None,
        state_vars: Some(&frame.state),
        frame_data: frame.data.as_ref(),
        aliases: &[],
        in_option_template: false,
    };
    for (name, state) in &frame.states {
        for (key, value) in &state.state {
            let path = vec![
                "states".to_string(),
                name.clone(),
                "state".to_string(),
                key.clone(),
            ];
            if !frame.state.contains_key(key) {
                errors.push(IrError::new(
                    &path,
                    IrErrorKind::BadState,
                    format!(
                        "frame state `{name}` sets `{key}`, which is not declared in the frame's `state`"
                    ),
                ));
            }
            check_finite_value(value, &path, errors);
            let mut refs = BTreeSet::new();
            token_refs_in_value(value, &mut refs);
            resolve_token_refs(themes, &refs, &path, errors);
            scan_value_strings(value, &path, RefPos::ValueTree, &ref_ctx, errors);
        }
    }
}

/// Class paint bundles: value checks on the class style and on each state
/// layer's own style. The id-keyed `nodes` patches of a full layer are
/// verified against the root body in `check_frame` (same body rule).
fn check_classes(frame: &Frame, themes: Option<(&ThemeSet, &ThemeRef)>, errors: &mut Vec<IrError>) {
    let ref_ctx = RefCtx {
        schema: None,
        events_decl: None,
        state_vars: Some(&frame.state),
        frame_data: frame.data.as_ref(),
        aliases: &[],
        in_option_template: false,
    };
    for (name, class) in &frame.classes {
        let base = vec!["classes".to_string(), name.clone()];
        check_finite_style(&class.style, &base, errors);
        let mut refs = BTreeSet::new();
        token_refs_in_style(&class.style, &mut refs);
        resolve_token_refs(themes, &refs, &base, errors);
        scan_style_strings(&class.style, &base, RefPos::Style, &ref_ctx, errors);
        for (state_name, layer) in &class.states {
            let path = vec![
                "classes".to_string(),
                name.clone(),
                "states".to_string(),
                state_name.clone(),
            ];
            let style = match layer {
                StateLayer::Sugar(style) => style,
                StateLayer::Full { style, .. } => style,
            };
            check_finite_style(style, &path, errors);
            let mut refs = BTreeSet::new();
            token_refs_in_style(style, &mut refs);
            resolve_token_refs(themes, &refs, &path, errors);
            scan_style_strings(style, &path, RefPos::Style, &ref_ctx, errors);
        }
    }
}

// ---------------------------------------------------------------------------
// Node walk
// ---------------------------------------------------------------------------

/// The layout context a node is walked with.
#[derive(Debug, Clone, Copy)]
enum ParentCtx {
    /// The node is the body root: no parent layout exists.
    Root,
    /// The parent's effective layout is known.
    Layout(Layout),
    /// The parent's layout is a hole/ref or unresolvable: context checks skip.
    Unknown,
}

/// The resolved kind of a node id inside a body, for patch verification.
#[derive(Debug, Clone)]
enum BodyKind {
    Primitive(NodeType),
    Component(String),
    /// Unresolvable type: the id exists, content checks skip.
    Unknown,
}

/// Typed view over the shared `box` prop block, read from any of the six box
/// prop structs. Accessors conflate "absent" with the documented default
/// (`layout` reads as `column` when absent); a hole/ref reads as `None`
/// (unresolved at validation time, context checks skip).
struct BoxBlock<'a> {
    layout: Option<Layout>,
    wrap: Option<bool>,
    columns_present: bool,
    /// The declared track list, when statically known (a literal value;
    /// holes/refs read as `None`).
    columns_value: Option<&'a [GridTrack]>,
    position: Option<&'a StackPosition>,
    gap: Option<&'a Token>,
    row_gap: Option<&'a Token>,
    col_gap: Option<&'a Token>,
    padding: Option<&'a Spacing>,
    margin: Option<&'a Spacing>,
}

/// The `box` block of a typed props value, when the variant carries one.
fn box_block(props: &PrimitiveProps) -> Option<BoxBlock<'_>> {
    macro_rules! block {
        ($p:expr) => {
            Some(BoxBlock {
                layout: $p.layout_or_default(),
                wrap: match &$p.wrap {
                    Some(Prop::Value(v)) => Some(*v),
                    _ => None,
                },
                columns_present: $p.columns.is_some(),
                columns_value: match &$p.columns {
                    Some(Prop::Value(v)) => Some(v.as_slice()),
                    _ => None,
                },
                position: match &$p.position {
                    Some(Prop::Value(v)) => Some(v),
                    _ => None,
                },
                gap: match &$p.gap {
                    Some(Prop::Value(v)) => Some(v),
                    _ => None,
                },
                row_gap: match &$p.row_gap {
                    Some(Prop::Value(v)) => Some(v),
                    _ => None,
                },
                col_gap: match &$p.col_gap {
                    Some(Prop::Value(v)) => Some(v),
                    _ => None,
                },
                padding: match &$p.padding {
                    Some(Prop::Value(v)) => Some(v),
                    _ => None,
                },
                margin: match &$p.margin {
                    Some(Prop::Value(v)) => Some(v),
                    _ => None,
                },
            })
        };
    }
    match props {
        PrimitiveProps::Page(p) | PrimitiveProps::Container(p) => block!(p),
        PrimitiveProps::Overlay(p) => block!(p),
        PrimitiveProps::Button(p) => block!(p),
        PrimitiveProps::Checkbox(p) => block!(p),
        PrimitiveProps::Radio(p) => block!(p),
        PrimitiveProps::Switch(p) => block!(p),
        _ => None,
    }
}

fn parse_layout(s: &str) -> Option<Layout> {
    match s {
        "row" => Some(Layout::Row),
        "column" => Some(Layout::Column),
        "grid" => Some(Layout::Grid),
        "stack" => Some(Layout::Stack),
        _ => None,
    }
}

fn layout_name(layout: Layout) -> &'static str {
    match layout {
        Layout::Row => "row",
        Layout::Column => "column",
        Layout::Grid => "grid",
        Layout::Stack => "stack",
    }
}

struct Walker<'a, 'e> {
    scope: Scope<'a>,
    /// Set while walking a component body: `@props.x` refs must be declared.
    schema: Option<&'a BTreeMap<String, String>>,
    /// Set while walking a component body: `@events.x` holes must be
    /// declared in the component's `events`.
    events_decl: Option<&'a BTreeMap<String, String>>,
    /// Frame state declarations (select option type matching, state ref
    /// scope); `None` = no frame context (registry bodies).
    state_vars: Option<&'a BTreeMap<String, StateVar>>,
    /// Frame data declaration (data ref scope).
    frame_data: Option<&'a FrameData>,
    /// Frame class declarations (`node.class` checks); frame bodies.
    classes: Option<&'a BTreeMap<String, ClassDef>>,
    /// Token resolution context; frame bodies when the context carries themes.
    themes: Option<(&'a ThemeSet, &'a ThemeRef)>,
    /// Enclosing repeat/options aliases, outermost first (alias ref scope).
    aliases: Vec<AliasBinding>,
    /// Inside a select option template (`@option.*` scope).
    in_option_template: bool,
    /// Ids collected in this body and their resolved kinds.
    ids: BTreeMap<String, BodyKind>,
    /// Id-keyed references collected during the walk, verified in
    /// [`Walker::finish_body`]: (path, target id, what the reference is).
    id_refs: Vec<(Vec<String>, String, &'static str)>,
    /// Id-keyed patches from node state layers, verified in `finish_body`.
    patches: Vec<(Vec<String>, String, &'a NodePatch)>,
    /// Radio group membership: (path, group, two-way `value` binding).
    radios: Vec<(Vec<String>, String, Option<String>)>,
    errors: &'e mut Vec<IrError>,
}

impl<'a, 'e> Walker<'a, 'e> {
    fn error(&mut self, path: &[String], kind: IrErrorKind, message: impl Into<String>) {
        self.errors.push(IrError::new(path, kind, message));
    }

    /// Uniform `@`-ref scope validation of one string in this walker's
    /// context (Wave 3D1b B9/B10).
    fn scan_ref(&mut self, s: &str, path: &[String], pos: RefPos) {
        let ctx = RefCtx {
            schema: self.schema,
            events_decl: self.events_decl,
            state_vars: self.state_vars,
            frame_data: self.frame_data,
            aliases: &self.aliases,
            in_option_template: self.in_option_template,
        };
        scan_ref(&ctx, s, path, pos, self.errors);
    }

    /// Scan every string of an `IrValue` tree in this walker's context.
    fn scan_value(&mut self, value: &IrValue, path: &[String], pos: RefPos) {
        let ctx = RefCtx {
            schema: self.schema,
            events_decl: self.events_decl,
            state_vars: self.state_vars,
            frame_data: self.frame_data,
            aliases: &self.aliases,
            in_option_template: self.in_option_template,
        };
        scan_value_strings(value, path, pos, &ctx, self.errors);
    }

    /// Scan every string of a style in this walker's context.
    fn scan_style(&mut self, style: &Style, path: &[String], pos: RefPos) {
        let ctx = RefCtx {
            schema: self.schema,
            events_decl: self.events_decl,
            state_vars: self.state_vars,
            frame_data: self.frame_data,
            aliases: &self.aliases,
            in_option_template: self.in_option_template,
        };
        scan_style_strings(style, path, pos, &ctx, self.errors);
    }

    fn walk_node(&mut self, node: &'a Node, path: &mut Vec<String>, parent: ParentCtx) {
        path.push(node.id.clone());

        if node.id.trim().is_empty() {
            self.error(path, IrErrorKind::BadData, "node id must not be empty");
        }

        let resolved = self.scope.resolve(&node.kind);

        // Node ids are unique per body; a component instance contributes its
        // own id and its inline children, never its definition's tree.
        let body_kind = match resolved {
            Some(Target::Primitive(p)) => BodyKind::Primitive(p),
            Some(Target::Component(_)) => BodyKind::Component(node.kind.clone()),
            None => BodyKind::Unknown,
        };
        if self.ids.insert(node.id.clone(), body_kind).is_some() {
            self.error(
                path,
                IrErrorKind::DuplicateId,
                format!("node id `{}` is repeated in this body", node.id),
            );
        }

        // `repeat.over` is evaluated in the ENCLOSING scope; the node's own
        // alias scopes over the node itself (its bindings, props, visible,
        // a11y) and its whole subtree.
        let has_alias = if let Some(repeat) = &node.repeat {
            self.scan_ref(&repeat.over, path, RefPos::RepeatOver);
            self.aliases.push(AliasBinding {
                name: repeat.alias.clone(),
                over: Some(repeat.over.clone()),
            });
            true
        } else {
            false
        };

        match resolved {
            None => {
                let message = format!(
                    "unknown node type `{}`: not a primitive and not a registered component",
                    node.kind
                );
                self.error(path, IrErrorKind::UnknownType, message);
            }
            Some(Target::Primitive(primitive)) => {
                self.check_contract(node, primitive, path);
                self.check_instance_only_fields(node, path, primitive);
                // Only interactive primitives owe a label (docs/ir-data-events.md §3).
                let requires_label = primitive.is_interactive();
                self.check_a11y(node, path, requires_label);
                self.check_box_props(node, path, parent);
                self.check_span_prop(node, path, parent);
                // Event names against the per-primitive contract (B3).
                self.check_event_contract(node, primitive, path);
            }
            Some(Target::Component(component)) => {
                self.check_instance(node, component, path);
                match self.scope.contract(&node.kind) {
                    Ok(contract) => {
                        self.check_contract(node, contract, path);
                        self.check_instance_only_fields(node, path, contract);
                        self.check_instance_geometry_groups(node, component, contract, path);
                    }
                    Err(message) => self.error(path, IrErrorKind::UnknownType, message),
                }
                // The instance forwards a11y to the component root, which
                // carries the requirement (checked in its own body).
                self.check_a11y(node, path, false);
                // Instance event keys must be within the declaring
                // component's `events` (B3).
                self.check_instance_events(node, component, path);
            }
        }

        self.collect_radio(node, resolved, path);

        // Grid child placement of this node's direct children (when the node
        // is a statically-grid box with a statically-known track list).
        self.check_grid_child_spans(node, resolved, path);

        // `node.class` against the frame's class declarations (frame bodies
        // only; a registry body's classes resolve at the using frame).
        if let Some(classes) = self.classes {
            for name in &node.class {
                if !classes.contains_key(name) {
                    self.error(
                        path,
                        IrErrorKind::DanglingRef,
                        format!("class `{name}` is not declared in the frame's `classes`"),
                    );
                }
            }
        }

        self.check_refs(node, path);
        self.check_props_refs(node, path);
        self.check_options(node, path);
        self.check_select_option_types(node, resolved, path);
        self.check_node_values(node, path);

        // Id-keyed patches of the node's own state layers, verified in
        // finish_body against the complete body index.
        for layer in node.states.values() {
            if let StateLayer::Full { nodes, .. } = layer {
                for (target, patch) in nodes {
                    self.patches.push((path.clone(), target.clone(), patch));
                }
            }
        }

        let child_ctx = self.child_context(node, resolved);
        for child in &node.children {
            self.walk_node(child, path, child_ctx);
        }

        if has_alias {
            self.aliases.pop();
        }
        path.pop();
    }

    /// Event names of a primitive node against the per-primitive contract
    /// table (docs/ir-data-events.md §2, Wave 3D1b B3).
    ///
    /// Escape hatch (Wave 3D2, reconciling docs/ir-primitives.md §1 — "a
    /// hand-composed control (container + event + explicit a11y.role) is
    /// always possible"): the structural primitives (`page`, `container`,
    /// `text`, `image`), whose contract table is empty, accept any event key
    /// WHEN the node sets an explicit non-empty `a11y.role`; without one
    /// they remain `BadEventRef`. Interactive primitives keep their contract
    /// tables unchanged — the hatch never widens them.
    fn check_event_contract(&mut self, node: &Node, contract: NodeType, path: &[String]) {
        let valid = event_contract(contract);
        let hand_composed = matches!(
            contract,
            NodeType::Page | NodeType::Container | NodeType::Text | NodeType::Image
        ) && node
            .a11y
            .as_ref()
            .and_then(|a11y| a11y.role.as_deref())
            .is_some_and(|role| !role.trim().is_empty());
        for name in node.events.keys() {
            if hand_composed {
                continue;
            }
            if !valid.iter().any(|(event, _)| event == name) {
                let listed = valid
                    .iter()
                    .map(|(event, _)| *event)
                    .collect::<Vec<_>>()
                    .join(", ");
                self.error(
                    path,
                    IrErrorKind::BadEventRef,
                    format!(
                        "event `{name}` is not exposed by `{}` (valid: {})",
                        contract.as_str(),
                        if listed.is_empty() {
                            "none".to_string()
                        } else {
                            listed
                        }
                    ),
                );
            }
        }
    }

    /// Event keys of a component instance against the declaring component's
    /// `events` declaration (Wave 3D1b B3).
    fn check_instance_events(&mut self, node: &Node, component: &Component, path: &[String]) {
        for name in node.events.keys() {
            if !component.events.contains_key(name) {
                self.error(
                    path,
                    IrErrorKind::BadEventRef,
                    format!(
                        "event `{name}` is not declared in the `events` of component `{}`",
                        node.kind
                    ),
                );
            }
        }
    }

    /// Parent-context and token-group rules of the shared `box` prop block
    /// (docs/ir-primitives.md `container`, docs/ir-styles.md §1). Typed box
    /// props only; instance-map placement props get the token-group check in
    /// [`Walker::check_instance_geometry_groups`].
    fn check_box_props(&mut self, node: &Node, path: &[String], parent: ParentCtx) {
        let Props::Primitive(pp) = &node.props else {
            return;
        };
        let Some(block) = box_block(pp) else {
            return;
        };

        if block.layout == Some(Layout::Grid) && !block.columns_present {
            self.error(
                path,
                IrErrorKind::MissingRequiredProp,
                "`layout` is `grid` but `columns` is not declared",
            );
        }

        if block.wrap == Some(true)
            && let Some(layout @ (Layout::Grid | Layout::Stack)) = block.layout
        {
            self.error(
                path,
                IrErrorKind::BadData,
                format!(
                    "prop `wrap` is only valid on `row`/`column` layouts, found `{}`",
                    layout_name(layout)
                ),
            );
        }

        if let Some(position) = block.position {
            match parent {
                ParentCtx::Layout(Layout::Stack) => {}
                ParentCtx::Layout(layout) => {
                    self.error(
                        path,
                        IrErrorKind::BadData,
                        format!(
                            "prop `position` is only valid inside a `layout: \"stack\"` parent, found `{}`",
                            layout_name(layout)
                        ),
                    );
                }
                ParentCtx::Root => {
                    self.error(
                        path,
                        IrErrorKind::BadData,
                        "prop `position` is only valid inside a `layout: \"stack\"` parent; the body root has no parent",
                    );
                }
                ParentCtx::Unknown => {}
            }
            if let Some(anchor) = &position.anchor {
                self.id_refs
                    .push((path.to_vec(), anchor.clone(), "stack `position.anchor`"));
            }
        }

        // Spacing props reference the `$space.*` token group
        // (docs/ir.md, docs/ir-primitives.md, docs/ir-styles.md §1).
        for (name, token) in [
            ("gap", block.gap),
            ("row_gap", block.row_gap),
            ("col_gap", block.col_gap),
        ] {
            if let Some(token) = token {
                self.check_space_str(name, token.as_str(), path);
            }
        }
        for (name, spacing) in [("padding", block.padding), ("margin", block.margin)] {
            if let Some(spacing) = spacing {
                for token in spacing.refs() {
                    self.check_space_str(name, token.as_str(), path);
                }
            }
        }

        // Overlay anchoring to a trigger node id (same-body reference).
        if let Props::Primitive(PrimitiveProps::Overlay(overlay)) = &node.props
            && let Some(Prop::Value(anchor)) = &overlay.anchor
        {
            self.id_refs
                .push((path.to_vec(), anchor.clone(), "overlay `anchor`"));
        }
    }

    /// Parent-context and combination rules of the `span` prop
    /// (docs/ir-primitives.md, "Grid child placement"): only inside a
    /// `layout: "grid"` parent, never on an `overlay` (it escapes the flow
    /// and consumes no cell), never combined with `repeat` (every instance
    /// would claim the same cell). Every primitive accepts the prop — a grid
    /// child can be a leaf. A span holding a hole/ref is unresolved at
    /// validation time: the checks skip it (the renderer resolves it at
    /// render time).
    fn check_span_prop(&mut self, node: &Node, path: &[String], parent: ParentCtx) {
        let Props::Primitive(pp) = &node.props else {
            return;
        };
        let Some(Prop::Value(_)) = pp.span_prop() else {
            return;
        };
        if matches!(pp, PrimitiveProps::Overlay(_)) {
            self.error(
                path,
                IrErrorKind::BadData,
                "prop `span` is not valid on an `overlay` node: overlays escape the flow and consume no grid cell",
            );
            return;
        }
        if node.repeat.is_some() {
            self.error(
                path,
                IrErrorKind::BadData,
                "prop `span` cannot be combined with `repeat`: every instance would claim the same cell",
            );
        }
        match parent {
            ParentCtx::Layout(Layout::Grid) => {}
            ParentCtx::Layout(layout) => {
                self.error(
                    path,
                    IrErrorKind::BadData,
                    format!(
                        "prop `span` is only valid inside a `layout: \"grid\"` parent, found `{}`",
                        layout_name(layout)
                    ),
                );
            }
            ParentCtx::Root => {
                self.error(
                    path,
                    IrErrorKind::BadData,
                    "prop `span` is only valid inside a `layout: \"grid\"` parent; the body root has no parent",
                );
            }
            ParentCtx::Unknown => {}
        }
    }

    /// Whether a direct child of a grid consumes a cell: overlays escape the
    /// flow (hoisted out of the plan tree before conversion) and consume
    /// none — the same set `hoist_overlays` removes at render time. A
    /// component instance consumes a cell unless its root is an overlay.
    fn consumes_grid_cell(&self, child: &Node) -> bool {
        match self.scope.resolve(&child.kind) {
            Some(Target::Primitive(NodeType::Overlay)) => false,
            Some(Target::Component(component)) => !matches!(
                self.scope.resolve(&component.root.kind),
                Some(Target::Primitive(NodeType::Overlay))
            ),
            _ => true,
        }
    }

    /// Hard-error checks of the direct children's literal `span` values
    /// against a statically-`grid` parent's declared track list
    /// (docs/ir-primitives.md, "Grid child placement"): out-of-range
    /// columns, cells claimed by another child's explicit span, rows claimed
    /// by more children than there are columns, and any span on an auto-fit
    /// grid (a single adaptive track — its column count resolves from the
    /// available width at layout time, so span can be neither validated nor
    /// honored there).
    ///
    /// The checks run the same placement algorithm the renderer uses
    /// ([`assign_grid_cells`]) over the declared child list: visibility-blind
    /// (a `visible` prop is runtime state) and excluding overlay children.
    /// Children whose span holds a hole/ref skip (unresolved at validation
    /// time); a missing or unresolved `columns` list skips too (absent
    /// `columns` on a grid is already a `MissingRequiredProp` error).
    fn check_grid_child_spans(
        &mut self,
        node: &'a Node,
        resolved: Option<Target>,
        path: &mut Vec<String>,
    ) {
        let Some(Target::Primitive(_)) = resolved else {
            return;
        };
        let Props::Primitive(pp) = &node.props else {
            return;
        };
        let Some(block) = box_block(pp) else {
            return;
        };
        if block.layout != Some(Layout::Grid) {
            return;
        }
        let Some(tracks) = block.columns_value else {
            return;
        };

        // The consuming children's literal spans, aligned with their index
        // in `node.children`.
        let mut spans: Vec<Option<GridSpan>> = Vec::new();
        let mut owners: Vec<usize> = Vec::new();
        for (i, child) in node.children.iter().enumerate() {
            if !self.consumes_grid_cell(child) {
                continue;
            }
            let span = match &child.props {
                Props::Primitive(cpp) => match cpp.span_prop() {
                    Some(Prop::Value(span)) => Some(*span),
                    _ => None,
                },
                Props::Component(_) => None,
            };
            spans.push(span);
            owners.push(i);
        }

        // Auto-fit grid: the column count is width-derived, not static.
        if matches!(tracks, [GridTrack::Adaptive { .. }]) {
            for (k, span) in spans.iter().enumerate() {
                if span.is_some() {
                    path.push(node.children[owners[k]].id.clone());
                    self.error(
                        path,
                        IrErrorKind::BadData,
                        "prop `span` is not valid on an auto-fit grid (a single adaptive track): the column count resolves from the available width at layout time",
                    );
                    path.pop();
                }
            }
            return;
        }

        let assignment = assign_grid_cells(&spans, tracks.len());
        for rejection in &assignment.rejected {
            let child = &node.children[owners[rejection.child]];
            let span = spans[rejection.child].expect("a rejected child declared a span");
            let message = match rejection.reason {
                GridRejectionReason::ColumnOutOfRange => format!(
                    "span column {} exceeds the grid's {} declared column(s)",
                    span.col.unwrap_or(0),
                    tracks.len()
                ),
                GridRejectionReason::CellAlreadyClaimed => format!(
                    "span [{}, {}] conflicts with another child's explicit span: the cell is already claimed",
                    span.col.unwrap_or(0),
                    span.row.unwrap_or(0)
                ),
                GridRejectionReason::RowFull => format!(
                    "span row {} is already fully occupied by earlier children",
                    span.row.unwrap_or(0)
                ),
            };
            path.push(child.id.clone());
            self.error(path, IrErrorKind::BadData, message);
            path.pop();
        }
    }

    /// A spacing token ref must reference the `$space.*` group. Only `$...`
    /// strings are checked; holes/refs are unresolved at validation time.
    fn check_space_str(&mut self, name: &str, value: &str, path: &[String]) {
        if value.starts_with('$') && !value.starts_with("$space.") {
            self.error(
                path,
                IrErrorKind::TypeMismatch,
                format!("prop `{name}` must reference the `$space.*` token group, found `{value}`"),
            );
        }
    }

    /// Instance props: declared in `props_schema` (and type-checked against
    /// the parsed type expression, Wave 3D1b B6), or placement geometry the
    /// component root itself accepts.
    fn check_instance(&mut self, node: &Node, component: &Component, path: &[String]) {
        let root_contract = self.scope.contract(&node.kind).ok();
        let map = match &node.props {
            Props::Component(map) => map,
            Props::Primitive(_) => {
                self.error(
                    path,
                    IrErrorKind::TypeMismatch,
                    format!(
                        "instance props of component `{}` must be a plain map, not tagged primitive props",
                        node.kind
                    ),
                );
                return;
            }
        };
        for (name, value) in map {
            if let Some(expression) = component.props_schema.get(name) {
                // Malformed expressions are reported at the body scan /
                // registry load, not duplicated here.
                if let Ok(expr) = TypeExpr::parse(expression)
                    && let Err(message) = expr.check_value(value)
                {
                    self.error(
                        path,
                        IrErrorKind::TypeMismatch,
                        format!(
                            "instance prop `{name}` of `{}`: {message} (expected {})",
                            node.kind,
                            expr.describe()
                        ),
                    );
                }
                continue;
            }
            let accepted_here = root_contract
                .map(|contract| {
                    is_geometry_prop(name) && accepted_props(contract).contains(&name.as_str())
                })
                .unwrap_or(false);
            if !accepted_here {
                let root = match root_contract {
                    Some(contract) => contract.as_str(),
                    None => "unknown",
                };
                self.error(
                    path,
                    IrErrorKind::UnknownProp,
                    format!(
                        "instance prop `{name}` is not declared in the props_schema of `{}` and is not placement geometry of its root `{root}`",
                        node.kind
                    ),
                );
            }
        }
    }

    /// Spacing props of a component instance are placement geometry when the
    /// root contract accepts them (and the component does not declare its own
    /// prop of that name); their token refs must stay in `$space.*`.
    fn check_instance_geometry_groups(
        &mut self,
        node: &Node,
        component: &Component,
        contract: NodeType,
        path: &[String],
    ) {
        let Props::Component(map) = &node.props else {
            return;
        };
        for (name, value) in map {
            if component.props_schema.contains_key(name) {
                continue;
            }
            if !(is_geometry_prop(name) && accepted_props(contract).contains(&name.as_str())) {
                continue;
            }
            match name.as_str() {
                "gap" | "row_gap" | "col_gap" => {
                    if let IrValue::Str(s) = value {
                        self.check_space_str(name, s, path);
                    }
                }
                "padding" | "margin" => match value {
                    IrValue::Str(s) => self.check_space_str(name, s, path),
                    IrValue::List(items) => {
                        for item in items {
                            if let IrValue::Str(s) = item {
                                self.check_space_str(name, s, path);
                            }
                        }
                    }
                    _ => {}
                },
                _ => {}
            }
        }
    }

    /// Checks shared by a primitive and a component instance (through its root
    /// contract).
    fn check_contract(&mut self, node: &Node, contract: NodeType, path: &[String]) {
        if contract.is_leaf() && !node.children.is_empty() {
            self.error(
                path,
                IrErrorKind::BadData,
                format!(
                    "`{}` is a leaf and cannot have children (found {})",
                    contract.as_str(),
                    node.children.len()
                ),
            );
        }

        if !node.states.is_empty() {
            if !contract.is_interactive() {
                self.error(
                    path,
                    IrErrorKind::BadState,
                    format!(
                        "`states` is only allowed on interactive primitives, `{}` is not one",
                        contract.as_str()
                    ),
                );
            } else {
                let valid = contract.state_names();
                for name in node.states.keys() {
                    if !valid.contains(&name.as_str()) {
                        self.error(
                            path,
                            IrErrorKind::BadState,
                            format!(
                                "state `{name}` is not exposed by `{}` (valid: {})",
                                contract.as_str(),
                                valid.join(", ")
                            ),
                        );
                    }
                }
            }
        }

        self.check_bindings(node, contract, path);
    }

    fn check_bindings(&mut self, node: &Node, contract: NodeType, path: &[String]) {
        for (name, value) in &node.bindings {
            // Uniform ref scope validation (Wave 3D1b B9/B10).
            self.scan_ref(value, path, RefPos::Binding);

            // A `style.<key>` binding is the data-driven style channel (repeat
            // aliases, data rows); the style vocabulary itself is not closed here.
            if name.starts_with("style.") {
                continue;
            }
            if contract.two_way_bindings().contains(&name.as_str()) {
                continue;
            }
            if accepted_props(contract).contains(&name.as_str()) {
                // One-way binding into a prop (state -> UI).
                continue;
            }
            if name == "value" || name == "checked" {
                self.error(
                    path,
                    IrErrorKind::BadBinding,
                    format!(
                        "`{name}` is not a two-way binding of `{}` (two-way: {})",
                        contract.as_str(),
                        if contract.two_way_bindings().is_empty() {
                            "none".to_string()
                        } else {
                            contract.two_way_bindings().join(", ")
                        }
                    ),
                );
            } else {
                self.error(
                    path,
                    IrErrorKind::BadBinding,
                    format!(
                        "unknown binding target `{name}`: not a `{}` prop, not `style.<key>`, not a two-way binding",
                        contract.as_str()
                    ),
                );
            }
        }
    }

    /// Fields that only make sense on one primitive (`options` of a `select`).
    fn check_instance_only_fields(&mut self, node: &Node, path: &[String], contract: NodeType) {
        if node.options.is_some() && contract != NodeType::Select {
            self.error(
                path,
                IrErrorKind::BadData,
                format!(
                    "`options` is a `select` field, `{}` does not take it",
                    contract.as_str()
                ),
            );
        }
    }

    fn check_a11y(&mut self, node: &Node, path: &[String], required: bool) {
        match &node.a11y {
            Some(a11y) if a11y.label.trim().is_empty() => {
                self.error(path, IrErrorKind::BadData, "`a11y.label` must not be empty");
            }
            None if required => {
                self.error(
                    path,
                    IrErrorKind::MissingRequiredProp,
                    format!("`{}` requires `a11y.label`", node.kind),
                );
            }
            _ => {}
        }
    }

    /// `visible` and `events` values are references, never expressions;
    /// both go through the uniform scope scan (Wave 3D1b B9/B10).
    fn check_refs(&mut self, node: &Node, path: &[String]) {
        if let Some(visible) = &node.visible {
            self.scan_ref(visible, path, RefPos::Visible);
        }

        for value in node.events.values() {
            self.scan_ref(value, path, RefPos::Event);
        }

        if let Some(repeat) = &node.repeat {
            // `repeat.over` itself is scanned in `walk_node` (enclosing
            // scope); only the alias declaration is checked here.
            if repeat.alias.trim().is_empty() {
                self.error(
                    path,
                    IrErrorKind::BadData,
                    "`repeat.as` must name the loop variable",
                );
            }
        }

        if let Some(a11y) = &node.a11y
            && let Some(role) = &a11y.role
            && role.trim().is_empty()
        {
            self.error(
                path,
                IrErrorKind::BadData,
                "`a11y.role` must not be empty when present",
            );
        }
    }

    /// Uniform string scan of a node's props, style, state-layer styles and
    /// a11y label (Wave 3D1b B9/B10). `visible`, `repeat.over` and `options`
    /// are scanned at their own sites (`check_refs`, `walk_node`,
    /// `check_options`); patches are scanned in `verify_patch`.
    fn check_props_refs(&mut self, node: &Node, path: &[String]) {
        // Props strings: typed primitive props via their transparent JSON
        // form, component-map values directly — holes AND runtime refs.
        let props = &node.props;
        for_each_prop_string(props, &mut |s| self.scan_ref(s, path, RefPos::Prop));

        // Style values (IrValue strings).
        self.scan_style(&node.style, path, RefPos::Style);

        // State-layer styles.
        for layer in node.states.values() {
            let style = match layer {
                StateLayer::Sugar(style) => style,
                StateLayer::Full { style, .. } => style,
            };
            self.scan_style(style, path, RefPos::Style);
        }

        // a11y label.
        if let Some(a11y) = &node.a11y {
            self.scan_ref(&a11y.label, path, RefPos::A11yLabel);
        }
    }

    fn check_options(&mut self, node: &'a Node, path: &mut Vec<String>) {
        let Some(options) = &node.options else {
            return;
        };

        match options {
            SelectOptions::Ref(source) => {
                self.scan_ref(source, path, RefPos::OptionsRef);
            }
            SelectOptions::Inline { items } => {
                if items.is_empty() {
                    self.error(
                        path,
                        IrErrorKind::BadData,
                        "`options.items` must not be empty",
                    );
                }
                for item in items {
                    self.scan_value(&item.value, path, RefPos::ValueTree);
                }
            }
            SelectOptions::Mapped {
                over,
                items,
                alias,
                value,
                label,
                disabled,
                template,
            } => {
                if over.is_some() == items.is_some() {
                    self.error(
                        path,
                        IrErrorKind::BadData,
                        "`options` needs exactly one of `over` or `items`",
                    );
                }
                // `over` is evaluated in the ENCLOSING scope.
                if let Some(source) = over {
                    self.scan_ref(source, path, RefPos::OptionsOver);
                }
                if let Some(items) = items {
                    for item in items {
                        self.scan_value(&item.value, path, RefPos::ValueTree);
                    }
                }
                if alias.trim().is_empty() {
                    self.error(
                        path,
                        IrErrorKind::BadData,
                        "`options.as` must name the loop variable",
                    );
                }

                // The mappings and the template live in the option alias
                // scope; template nodes additionally carry `@option.*`.
                self.aliases.push(AliasBinding {
                    name: alias.clone(),
                    over: over.clone(),
                });
                for (field, mapping) in [
                    ("value", Some(value)),
                    ("label", Some(label)),
                    ("disabled", disabled.as_ref()),
                ] {
                    if let Some(mapping) = mapping {
                        self.scan_ref(mapping, path, RefPos::OptionsMapping(field));
                    }
                }

                if let Some(nodes) = template {
                    path.push("options.template".to_string());
                    let saved = self.in_option_template;
                    self.in_option_template = true;
                    for template_node in nodes {
                        if !template_node.events.is_empty() {
                            let mut node_path = path.clone();
                            node_path.push(template_node.id.clone());
                            self.error(
                                &node_path,
                                IrErrorKind::BadData,
                                "`options.template` nodes cannot declare `events`",
                            );
                        }
                        if template_node.repeat.is_some() {
                            let mut node_path = path.clone();
                            node_path.push(template_node.id.clone());
                            self.error(
                                &node_path,
                                IrErrorKind::BadData,
                                "`options.template` nodes cannot declare `repeat`",
                            );
                        }
                        // Template nodes render inside the select (a leaf):
                        // no parent layout context applies.
                        self.walk_node(template_node, path, ParentCtx::Unknown);
                    }
                    self.in_option_template = saved;
                    path.pop();
                }
                self.aliases.pop();
            }
        }
    }

    /// Select options type match, best-effort: when a select's two-way `value`
    /// binding targets a declared state var with a known kind, inline option
    /// values must match that kind. Skips silently when the binding is
    /// undeclared, the kind unknown, the options are a ref/mapped form (their
    /// values are runtime refs, not statically checkable), or the body is a
    /// registry component (the using frame's state is unknown there).
    fn check_select_option_types(
        &mut self,
        node: &Node,
        resolved: Option<Target>,
        path: &[String],
    ) {
        let Some(state_vars) = self.state_vars else {
            return;
        };
        let contract = match resolved {
            Some(Target::Primitive(p)) => Some(p),
            Some(Target::Component(_)) => self.scope.contract(&node.kind).ok(),
            None => None,
        };
        if contract != Some(NodeType::Select) {
            return;
        }
        let Some(binding) = node.bindings.get("value") else {
            return;
        };
        let Some(state_path) = binding.strip_prefix('@') else {
            return;
        };
        let Some(var) = state_vars.get(state_path) else {
            return;
        };
        let Some(SelectOptions::Inline { items }) = &node.options else {
            return;
        };
        for item in items {
            if !value_matches_kind(&item.value, &var.kind) {
                self.error(
                    path,
                    IrErrorKind::TypeMismatch,
                    format!(
                        "select option value {} does not match the kind `{}` of the bound state var `{state_path}`",
                        value_shape(&item.value),
                        var.kind
                    ),
                );
            }
        }
    }

    /// Value-level checks of one node: non-finite floats in every `IrValue`
    /// tree the node carries, and token resolution when themes are loaded.
    /// Typed `Number` fields inside primitive props are parse-shaped and out
    /// of scope (JSON cannot produce non-finite floats).
    fn check_node_values(&mut self, node: &Node, path: &[String]) {
        check_finite_style(&node.style, path, self.errors);
        if let Props::Component(map) = &node.props {
            for value in map.values() {
                check_finite_value(value, path, self.errors);
            }
        }
        for value in options_values(&node.options) {
            check_finite_value(value, path, self.errors);
        }
        for layer in node.states.values() {
            let style = match layer {
                StateLayer::Sugar(style) => style,
                StateLayer::Full { style, .. } => style,
            };
            check_finite_style(style, path, self.errors);
        }

        if self.themes.is_none() {
            return;
        }
        let mut refs = BTreeSet::new();
        token_refs_in_style(&node.style, &mut refs);
        token_refs_in_props(&node.props, &mut refs);
        for value in options_values(&node.options) {
            token_refs_in_value(value, &mut refs);
        }
        for layer in node.states.values() {
            let style = match layer {
                StateLayer::Sugar(style) => style,
                StateLayer::Full { style, .. } => style,
            };
            token_refs_in_style(style, &mut refs);
        }
        resolve_token_refs(self.themes, &refs, path, self.errors);
    }

    /// Radio group membership for the exclusivity rule (docs/ir-primitives.md,
    /// `radio`): all radios of a group bind the same state path. Literal groups
    /// only — a hole/ref group is unresolved at validation time. Component
    /// instances whose contract is `radio` read the group from the instance
    /// prop map (best-effort: a `group` key holding a literal string).
    fn collect_radio(&mut self, node: &Node, resolved: Option<Target>, path: &[String]) {
        let group = match resolved {
            Some(Target::Primitive(NodeType::Radio)) => match &node.props {
                Props::Primitive(PrimitiveProps::Radio(radio)) => match &radio.group {
                    Prop::Value(group) => Some(group.clone()),
                    _ => None,
                },
                _ => None,
            },
            Some(Target::Component(_)) => {
                if self.scope.contract(&node.kind) != Ok(NodeType::Radio) {
                    return;
                }
                match &node.props {
                    Props::Component(map) => match map.get("group") {
                        Some(IrValue::Str(group)) if !group.starts_with('@') => Some(group.clone()),
                        _ => None,
                    },
                    _ => None,
                }
            }
            _ => None,
        };
        if let Some(group) = group {
            self.radios
                .push((path.to_vec(), group, node.bindings.get("value").cloned()));
        }
    }

    /// The layout context children are walked with: the node's effective layout
    /// when known, `Unknown` when a hole/ref or an unresolvable type hides it.
    /// For a component instance the instance `layout` prop (placement geometry)
    /// wins, then the component root's own layout, one level deep.
    fn child_context(&self, node: &Node, resolved: Option<Target>) -> ParentCtx {
        match resolved {
            Some(Target::Primitive(p)) if p.is_box() => match &node.props {
                Props::Primitive(pp) => match box_block(pp) {
                    Some(block) => match block.layout {
                        Some(layout) => ParentCtx::Layout(layout),
                        None => ParentCtx::Unknown,
                    },
                    None => ParentCtx::Unknown,
                },
                // Absent props: the documented default layout is `column`.
                Props::Component(_) => ParentCtx::Layout(Layout::Column),
            },
            Some(Target::Primitive(_)) => ParentCtx::Unknown,
            Some(Target::Component(component)) => {
                if let Props::Component(map) = &node.props
                    && let Some(IrValue::Str(s)) = map.get("layout")
                    && let Some(layout) = parse_layout(s)
                {
                    return ParentCtx::Layout(layout);
                }
                match self.scope.resolve(&component.root.kind) {
                    Some(Target::Primitive(p)) if p.is_box() => match &component.root.props {
                        Props::Primitive(pp) => match box_block(pp) {
                            Some(block) => match block.layout {
                                Some(layout) => ParentCtx::Layout(layout),
                                None => ParentCtx::Unknown,
                            },
                            None => ParentCtx::Unknown,
                        },
                        Props::Component(_) => ParentCtx::Layout(Layout::Column),
                    },
                    _ => ParentCtx::Unknown,
                }
            }
            None => ParentCtx::Unknown,
        }
    }

    /// Post-walk verification against the complete body index: id-keyed
    /// references and patches must point into this body, and radio groups must
    /// bind one state path.
    fn finish_body(&mut self) {
        for (path, target, what) in std::mem::take(&mut self.id_refs) {
            if !self.ids.contains_key(&target) {
                self.error(
                    &path,
                    IrErrorKind::DanglingRef,
                    format!("{what} targets node id `{target}`, which does not exist in this body"),
                );
            }
        }
        for (path, target, patch) in std::mem::take(&mut self.patches) {
            self.verify_patch(&target, patch, &path);
        }
        self.check_radio_groups();
    }

    /// One id-keyed patch: the target must exist in this body, and the patch
    /// content must agree with the target's kind — a primitive target takes
    /// tagged props of its own type, a component target takes a map inside the
    /// component's `props_schema` (or placement geometry of its root). Holes
    /// inside the patch are checked against the enclosing component's schema.
    fn verify_patch(&mut self, target: &str, patch: &NodePatch, path: &[String]) {
        let Some(kind) = self.ids.get(target).cloned() else {
            self.error(
                path,
                IrErrorKind::DanglingRef,
                format!("patch targets node id `{target}`, which does not exist in this body"),
            );
            return;
        };
        match kind {
            BodyKind::Primitive(t) => match &patch.props {
                Props::Primitive(pp) => {
                    if pp.kind() != t {
                        self.error(
                            path,
                            IrErrorKind::BadPatch,
                            format!(
                                "patch props are tagged `{}` but the target node `{target}` is a `{}`",
                                pp.kind().as_str(),
                                t.as_str()
                            ),
                        );
                    }
                }
                Props::Component(map) => {
                    if !map.is_empty() {
                        self.error(
                            path,
                            IrErrorKind::BadPatch,
                            format!(
                                "patch props on the primitive target `{target}` must use the tagged `{}` shape",
                                t.as_str()
                            ),
                        );
                    }
                }
            },
            BodyKind::Component(name) => match &patch.props {
                Props::Primitive(_) => {
                    self.error(
                        path,
                        IrErrorKind::BadPatch,
                        format!(
                            "patch props on the component target `{target}` must be a plain map, not tagged primitive props"
                        ),
                    );
                }
                Props::Component(map) => {
                    if let Some(Target::Component(component)) = self.scope.resolve(&name) {
                        let root_contract = self.scope.contract(&name).ok();
                        for prop in map.keys() {
                            if component.props_schema.contains_key(prop) {
                                continue;
                            }
                            let geometry = root_contract
                                .map(|c| {
                                    is_geometry_prop(prop)
                                        && accepted_props(c).contains(&prop.as_str())
                                })
                                .unwrap_or(false);
                            if !geometry {
                                self.error(
                                    path,
                                    IrErrorKind::BadPatch,
                                    format!(
                                        "patch prop `{prop}` is not declared in the props_schema of `{name}` and is not placement geometry of its root"
                                    ),
                                );
                            }
                        }
                    }
                }
            },
            BodyKind::Unknown => {}
        }

        // Uniform string scan of the patch: props (typed JSON walk + map
        // values) and style. Holes are checked against the enclosing
        // component's schema through the scan (Wave 3D1b B9/B10).
        let props = &patch.props;
        for_each_prop_string(props, &mut |s| self.scan_ref(s, path, RefPos::Prop));
        self.scan_style(&patch.style, path, RefPos::Style);

        // Value-level checks inside the patch.
        check_finite_style(&patch.style, path, self.errors);
        if let Props::Component(map) = &patch.props {
            for value in map.values() {
                check_finite_value(value, path, self.errors);
            }
        }
        if self.themes.is_some() {
            let mut refs = BTreeSet::new();
            token_refs_in_style(&patch.style, &mut refs);
            token_refs_in_props(&patch.props, &mut refs);
            resolve_token_refs(self.themes, &refs, path, self.errors);
        }
    }

    /// Radio group exclusivity: within one body, all radios of a group that
    /// declare a two-way `value` binding must bind the same state path.
    fn check_radio_groups(&mut self) {
        let mut groups: BTreeMap<String, Vec<(Vec<String>, Option<String>)>> = BTreeMap::new();
        for (path, group, binding) in std::mem::take(&mut self.radios) {
            groups.entry(group).or_default().push((path, binding));
        }
        for (group, members) in groups {
            let paths: BTreeSet<&str> = members
                .iter()
                .filter_map(|(_, binding)| binding.as_deref())
                .collect();
            if paths.len() > 1 {
                let listed = paths.iter().copied().collect::<Vec<_>>().join(", ");
                let first = &members[0].0;
                self.error(
                    first,
                    IrErrorKind::BadState,
                    format!(
                        "radio group `{group}` binds different state paths ({listed}); all radios of a group must bind the same path"
                    ),
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Value-level helpers
// ---------------------------------------------------------------------------

/// Shape of an `IrValue`, for error messages.
fn value_shape(value: &IrValue) -> &'static str {
    match value {
        IrValue::Str(_) => "a string",
        IrValue::Int(_) => "an integer",
        IrValue::Float(_) => "a float",
        IrValue::Bool(_) => "a boolean",
        IrValue::Map(_) => "a map",
        IrValue::List(_) => "a list",
    }
}

/// Whether a value satisfies a declared state-var kind. Unknown kinds pass
/// (they are reported at the declaration site).
fn value_matches_kind(value: &IrValue, kind: &str) -> bool {
    match kind {
        "string" => matches!(value, IrValue::Str(_)),
        "number" => matches!(value, IrValue::Int(_) | IrValue::Float(_)),
        "bool" => matches!(value, IrValue::Bool(_)),
        _ => true,
    }
}

/// Every `IrValue` held by a style (the fields are the vocabulary).
fn style_values(style: &Style) -> impl Iterator<Item = &IrValue> {
    [
        &style.align,
        &style.background,
        &style.border,
        &style.border_color,
        &style.color,
        &style.justify,
        &style.line_height,
        &style.opacity,
        &style.radius,
        &style.scrollbar,
        &style.shadow,
        &style.typography,
    ]
    .into_iter()
    .flatten()
}

/// Reject non-finite floats in an `IrValue` tree. JSON cannot represent them;
/// this guards programmatically built documents.
fn check_finite_value(value: &IrValue, path: &[String], errors: &mut Vec<IrError>) {
    match value {
        IrValue::Float(f) if !f.is_finite() => {
            errors.push(IrError::new(
                path,
                IrErrorKind::BadData,
                "non-finite float value (NaN or infinite); JSON cannot represent it",
            ));
        }
        IrValue::Map(entries) => {
            for nested in entries.values() {
                check_finite_value(nested, path, errors);
            }
        }
        IrValue::List(items) => {
            for nested in items {
                check_finite_value(nested, path, errors);
            }
        }
        _ => {}
    }
}

fn check_finite_style(style: &Style, path: &[String], errors: &mut Vec<IrError>) {
    for value in style_values(style) {
        check_finite_value(value, path, errors);
    }
}

/// `$...` strings held by an `IrValue` tree.
fn token_refs_in_value(value: &IrValue, out: &mut BTreeSet<String>) {
    match value {
        IrValue::Str(s) => {
            if s.starts_with('$') {
                out.insert(s.clone());
            }
        }
        IrValue::Map(entries) => {
            for nested in entries.values() {
                token_refs_in_value(nested, out);
            }
        }
        IrValue::List(items) => {
            for nested in items {
                token_refs_in_value(nested, out);
            }
        }
        _ => {}
    }
}

fn token_refs_in_style(style: &Style, out: &mut BTreeSet<String>) {
    for value in style_values(style) {
        token_refs_in_value(value, out);
    }
}

/// `$...` strings held by a props value. The typed per-primitive structs
/// expose no public value accessor, so their half goes through the transparent
/// JSON form (serialization is shape-preserving; only strings are inspected).
fn token_refs_in_props(props: &Props, out: &mut BTreeSet<String>) {
    for_each_prop_string(props, &mut |s| {
        if s.starts_with('$') {
            out.insert(s.to_string());
        }
    });
}

/// Call `f` for every string held by a props value (typed primitive props via
/// their transparent JSON form, component maps directly). Serialization is
/// infallible for these structs (see `Document::to_json`).
fn for_each_prop_string(props: &Props, f: &mut impl FnMut(&str)) {
    fn walk(value: &serde_json::Value, f: &mut impl FnMut(&str)) {
        match value {
            serde_json::Value::String(s) => f(s),
            serde_json::Value::Array(items) => {
                for item in items {
                    walk(item, f);
                }
            }
            serde_json::Value::Object(map) => {
                for value in map.values() {
                    walk(value, f);
                }
            }
            _ => {}
        }
    }
    let json =
        serde_json::to_value(props).expect("JSON serialization is infallible for these structs");
    walk(&json, f);
}

/// Resolve collected token refs against the theme context; unresolved refs are
/// Error-severity `UnresolvedRef` findings. `None` context: no-op (the
/// shape-check-only mode).
fn resolve_token_refs(
    themes: Option<(&ThemeSet, &ThemeRef)>,
    refs: &BTreeSet<String>,
    path: &[String],
    errors: &mut Vec<IrError>,
) {
    let Some((themes, theme)) = themes else {
        return;
    };
    for reference in refs {
        if let Err(e) = themes.resolve_token(theme, reference) {
            errors.push(IrError::new(
                path,
                IrErrorKind::UnresolvedRef,
                format!(
                    "token ref `{reference}` does not resolve in theme `{}` mode `{}`: {e}",
                    theme.name, theme.mode
                ),
            ));
        }
    }
}

/// `IrValue` payloads of a select's options: inline items and the mapped
/// form's inline items. Template nodes are walked separately.
fn options_values(options: &Option<SelectOptions>) -> Vec<&IrValue> {
    let mut out = Vec::new();
    match options {
        Some(SelectOptions::Inline { items }) => out.extend(items.iter().map(|i| &i.value)),
        Some(SelectOptions::Mapped {
            items: Some(items), ..
        }) => out.extend(items.iter().map(|i| &i.value)),
        _ => {}
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{Theme, TokenGroup, TokenLeaf};

    fn example(path: &str) -> String {
        std::fs::read_to_string(format!("{}/examples/{}", env!("CARGO_MANIFEST_DIR"), path))
            .unwrap()
    }

    fn parse(path: &str) -> Document {
        Document::from_json(&example(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
    }

    fn messages(errors: &[IrError]) -> Vec<String> {
        errors.iter().map(|e| e.message.clone()).collect()
    }

    fn assert_message(errors: &[IrError], needle: &str) {
        assert!(
            errors.iter().any(|e| e.message.contains(needle)),
            "no error containing {needle:?} in {:#?}",
            messages(errors)
        );
    }

    #[test]
    fn finding_lines_carry_severity_path_kind_and_message() {
        let error = IrError::new(
            &["root".into(), "title".into()],
            IrErrorKind::BadData,
            "boom",
        );
        assert_eq!(error.format_finding(), "error root/title: [BadData] boom");
        let warning = IrError::warning(
            &["components".into(), "0".into()],
            IrErrorKind::UnresolvedRef,
            "boom",
        );
        assert_eq!(
            warning.format_finding(),
            "warning components/0: [UnresolvedRef] boom"
        );
        let document_level = IrError::new(&[], IrErrorKind::BadVersion, "boom");
        assert_eq!(
            document_level.format_finding(),
            "error [document]: [BadVersion] boom"
        );
    }

    /// No Error-severity finding (warnings are allowed).
    fn assert_valid(findings: &[IrError]) {
        let errors: Vec<_> = findings
            .iter()
            .filter(|e| e.severity == Severity::Error)
            .collect();
        assert!(errors.is_empty(), "expected no errors, got {errors:#?}");
    }

    fn findings(source: &str) -> Vec<IrError> {
        let doc = Document::from_json(source).unwrap();
        validate_in(&doc, &ValidationContext::default())
    }

    // -- positive: every example validates -------------------------------

    #[test]
    fn example_documents_validate() {
        // Every non-theme example document validates standalone (shape-check
        // mode: no themes loaded, no project components — the flatten examples
        // use primitives and frame-local components only).
        for (path, kind) in crate::EXAMPLE_DOCUMENTS {
            if *kind == "Theme" {
                continue;
            }
            let doc = parse(path);
            let findings = validate_in(&doc, &ValidationContext::default());
            assert_valid(&findings);
        }
    }

    #[test]
    fn catalog_example_validates() {
        // Frame-local components resolve inside the frame itself.
        validate(&parse("component_catalog_proto/catalog.frame.json"))
            .unwrap_or_else(|e| panic!("catalog.frame.json: {e:#?}"));
    }

    #[test]
    fn frame_without_the_project_registry_cannot_resolve_project_components() {
        // Resolution order is local > project > primitives: without the
        // project namespace `custom_button` is unknown. The frame also
        // carries no schema_version (centralized at the project root).
        let source = r#"{ "Frame": {
            "id": "probe",
            "theme": { "name": "brand", "mode": "light" },
            "viewport": { "preset": "desktop" },
            "root": { "id": "root", "type": "page",
                      "children": [ { "id": "cta", "type": "custom_button" } ] }
        } }"#;
        let errors = validate(&Document::from_json(source).unwrap()).unwrap_err();
        assert_message(&errors, "unknown node type `custom_button`");
    }

    #[test]
    fn design_system_unresolved_ref_is_a_warning_not_an_error() {
        // The `chip` entry resolves to nothing in scope: a Warning-severity
        // UnresolvedRef finding, which must not fail validate(). The
        // `custom_button` entry resolves through the project namespace.
        let registry = Document::from_json(
            r#"{ "ComponentRegistry": {
            "components": { "custom_button": {
                "props_schema": {},
                "root": { "id": "self", "type": "container" }
            } }
        } }"#,
        )
        .unwrap();
        let mut components = ProjectComponents::new();
        components
            .add_document("components/registry.json", &registry)
            .unwrap();
        let ctx = ValidationContext {
            components,
            themes: None,
        };
        let doc = Document::from_json(
            r#"{ "DesignSystem": {
            "meta": { "id": "default" },
            "parent": { "project": "app" },
            "theme": "brand",
            "components": [ { "ref": "custom_button" }, { "ref": "chip" } ]
        } }"#,
        )
        .unwrap();
        let findings = validate_in(&doc, &ctx);
        assert_valid(&findings);
        let warnings: Vec<_> = findings
            .iter()
            .filter(|e| e.severity == Severity::Warning)
            .collect();
        assert_eq!(warnings.len(), 1, "{findings:#?}");
        assert_eq!(warnings[0].kind, IrErrorKind::UnresolvedRef);
        assert_message(&findings, "design-system entry ref `chip`");
        // Warnings alone yield Ok from validate().
        validate(&doc).unwrap_or_else(|e| panic!("warnings must not fail validate(): {e:#?}"));
    }

    // -- step 2: type resolution ----------------------------------------

    fn frame_with_root(root_json: &str) -> Document {
        let source = format!(
            r#"{{ "Frame": {{
                "schema_version": "1.0.0",
                "id": "probe",
                "theme": {{ "name": "brand", "mode": "light" }},
                "viewport": {{ "preset": "desktop" }},
                "root": {root_json}
            }} }}"#
        );
        Document::from_json(&source).unwrap()
    }

    #[test]
    fn unknown_type_is_an_error_with_the_node_path() {
        let doc = frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [ { "id": "nope", "type": "date_picker" } ] }"#,
        );
        let errors = validate(&doc).unwrap_err();
        assert_eq!(errors.len(), 1, "{errors:#?}");
        assert_eq!(errors[0].path, vec!["root", "nope"]);
        assert_eq!(errors[0].kind, IrErrorKind::UnknownType);
        assert_message(&errors, "unknown node type `date_picker`");
    }

    #[test]
    fn component_id_equal_to_a_primitive_is_an_error() {
        let source = r#"{ "ComponentRegistry": {
            "schema_version": "1.0.0",
            "components": {
                "text": { "props_schema": {}, "root": { "id": "self", "type": "container" } }
            }
        } }"#;
        let doc = Document::from_json(source).unwrap();
        let errors = validate(&doc).unwrap_err();
        assert_message(&errors, "collides with a primitive name");
    }

    #[test]
    fn duplicate_component_id_across_files_is_an_error() {
        let source = r#"{ "ComponentRegistry": {
            "schema_version": "1.0.0",
            "components": {
                "card": { "props_schema": {}, "root": { "id": "self", "type": "container" } }
            }
        } }"#;
        let doc = Document::from_json(source).unwrap();
        let mut project = ProjectComponents::new();
        project.add_document("components/a.json", &doc).unwrap();
        let errors = project.add_document("components/b.json", &doc).unwrap_err();
        assert_message(
            &errors,
            "declared twice (`components/a.json` and `components/b.json`)",
        );
        assert_eq!(errors[0].kind, IrErrorKind::DuplicateId);
        // The namespace kept the first declaration.
        assert_eq!(project.len(), 1);
        assert_eq!(
            project.origin_of("card").map(|s| s.0.as_str()),
            Some("components/a.json")
        );
    }

    #[test]
    fn reserved_files_are_never_scanned() {
        let source = r#"{ "ComponentRegistry": {
            "schema_version": "1.0.0",
            "components": {
                "internal_card": { "props_schema": {}, "root": { "id": "self", "type": "container" } }
            }
        } }"#;
        let doc = Document::from_json(source).unwrap();
        let mut project = ProjectComponents::new();
        // Two reserved files must not collide with each other.
        project
            .add_document("components/_internal.json", &doc)
            .unwrap();
        project
            .add_document("components/_other.json", &doc)
            .unwrap();
        assert!(project.is_empty());
    }

    #[test]
    fn resolution_prefers_local_then_project() {
        let project_doc = r#"{ "ComponentRegistry": {
            "schema_version": "1.0.0",
            "components": {
                "badge": { "props_schema": { "label": "string" },
                           "root": { "id": "self", "type": "container" } }
            }
        } }"#;
        let mut project = ProjectComponents::new();
        project
            .add_document(
                "components/badge.json",
                &Document::from_json(project_doc).unwrap(),
            )
            .unwrap();
        let ctx = ValidationContext {
            components: project,
            themes: None,
        };

        // The project component resolves from a frame...
        let with_project = frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "b", "type": "badge", "props": { "label": "New" } }
               ] }"#,
        );
        assert_valid(&validate_in(&with_project, &ctx));

        // ... and a frame-local component of the same id wins over it.
        let local = r#"{ "Frame": {
            "schema_version": "1.0.0",
            "id": "probe",
            "theme": { "name": "brand", "mode": "light" },
            "viewport": { "preset": "desktop" },
            "components": {
                "badge": { "props_schema": { "tag": "string" },
                           "root": { "id": "self", "type": "container" } }
            },
            "root": { "id": "root", "type": "page", "children": [
                        { "id": "b", "type": "badge", "props": { "tag": "New" } }
                    ] }
        } }"#;
        let doc = Document::from_json(local).unwrap();
        assert_valid(&validate_in(&doc, &ctx));
    }

    // -- step 3: props ---------------------------------------------------

    #[test]
    fn wrong_props_fail_at_parse_time() {
        // Unknown prop inside the tagged object, wrong value kind, and a
        // missing required prop are all serde errors now, not validation
        // errors: the document does not parse.
        let cases = [
            // unknown prop inside the tagged text object
            r#"{ "id": "t", "type": "text", "props": { "text": { "contnet": "Typo" } } }"#,
            // wrong value kind for a known prop
            r#"{ "id": "c", "type": "select", "props": { "select": { "placeholder": 5 } } }"#,
            // missing required prop
            r#"{ "id": "img", "type": "image", "props": { "image": { "fit": "cover" } } }"#,
        ];
        for case in cases {
            let source = format!(
                r#"{{ "Frame": {{ "schema_version": "1.0.0", "id": "probe",
                    "theme": {{ "name": "brand", "mode": "light" }},
                    "viewport": {{ "preset": "desktop" }},
                    "root": {{ "id": "root", "type": "page", "children": [ {case} ] }} }} }}"#
            );
            assert!(
                Document::from_json(&source).is_err(),
                "should not parse: {case}"
            );
        }
    }

    #[test]
    fn props_tag_must_match_the_node_type() {
        // Parse-time behavior since the type-directed props dispatch (wave 1A):
        // a tag that does not match the node type is a parse error naming the
        // node id and type, not a validation error.
        let source = r#"{ "id": "title", "type": "text",
                      "props": { "button": { "label": "Typo" } } }"#;
        let frame = format!(
            r#"{{ "Frame": {{ "schema_version": "1.0.0", "id": "probe",
                "theme": {{ "name": "brand", "mode": "light" }},
                "viewport": {{ "preset": "desktop" }},
                "root": {{ "id": "root", "type": "page", "children": [ {source} ] }} }} }}"#
        );
        let err = Document::from_json(&frame).unwrap_err().to_string();
        assert!(err.contains("title") && err.contains("text"), "got: {err}");
    }

    #[test]
    fn untagged_props_on_a_primitive_are_unknown_fields() {
        // Parse-time behavior since the type-directed props dispatch (wave 1A):
        // a primitive node's props must be the single-key tagged object, so an
        // untagged map is a parse error, not a validation error.
        let source = r#"{ "id": "t", "type": "text",
                      "props": { "content": "x", "padding": "$space.2" } }"#;
        let frame = format!(
            r#"{{ "Frame": {{ "schema_version": "1.0.0", "id": "probe",
                "theme": {{ "name": "brand", "mode": "light" }},
                "viewport": {{ "preset": "desktop" }},
                "root": {{ "id": "root", "type": "page", "children": [ {source} ] }} }} }}"#
        );
        let err = Document::from_json(&frame).unwrap_err().to_string();
        assert!(err.contains("`t`") && err.contains("text"), "got: {err}");
    }

    #[test]
    fn leaf_geometry_is_accepted() {
        // Sizing on a leaf: allowed by the model (documented gap).
        validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "s", "type": "slider",
                      "props": { "slider": { "width": { "mode": "fill" }, "max": 10 } },
                      "a11y": { "label": "Volume" } }
               ] }"#,
        ))
        .unwrap();
    }

    #[test]
    fn box_layout_on_a_leaf_fails_at_parse() {
        let source = r#"{ "id": "t", "type": "text",
                      "props": { "text": { "content": "x", "padding": "$space.2" } } }"#;
        let frame = format!(
            r#"{{ "Frame": {{ "schema_version": "1.0.0", "id": "probe",
                "theme": {{ "name": "brand", "mode": "light" }},
                "viewport": {{ "preset": "desktop" }},
                "root": {{ "id": "root", "type": "page", "children": [ {source} ] }} }} }}"#
        );
        assert!(Document::from_json(&frame).is_err());
    }

    // -- step 4: components ---------------------------------------------

    #[test]
    fn undeclared_props_hole_in_a_body_is_an_error() {
        let source = r#"{ "ComponentRegistry": {
            "schema_version": "1.0.0",
            "components": {
                "tag": {
                    "props_schema": { "label": "string" },
                    "root": { "id": "self", "type": "container", "children": [
                        { "id": "l", "type": "text", "props": { "text": { "content": "@props.lable" } } }
                    ] }
                }
            }
        } }"#;
        let doc = Document::from_json(source).unwrap();
        let errors = validate(&doc).unwrap_err();
        assert!(
            errors.iter().any(|e| {
                e.path == vec!["components", "tag", "self", "l"]
                    && e.kind == IrErrorKind::UndeclaredHole
                    && e.message.contains("`@props.lable` is not declared")
            }),
            "{errors:#?}"
        );
    }

    #[test]
    fn instance_props_must_be_in_the_schema_or_placement_geometry() {
        let source = r#"{ "Frame": {
            "schema_version": "1.0.0",
            "id": "probe",
            "theme": { "name": "brand", "mode": "light" },
            "viewport": { "preset": "desktop" },
            "components": {
                "tag": { "props_schema": { "label": "string" },
                         "root": { "id": "self", "type": "container" } }
            },
            "root": { "id": "root", "type": "page", "children": [
                { "id": "ok", "type": "tag", "props": { "label": "a", "margin": "$space.1" } },
                { "id": "bad", "type": "tag", "props": { "lable": "b" } }
            ] }
        } }"#;
        let doc = Document::from_json(source).unwrap();
        let errors = validate(&doc).unwrap_err();
        assert_eq!(errors.len(), 1, "{errors:#?}");
        assert_eq!(errors[0].path, vec!["root", "bad"]);
        assert_eq!(errors[0].kind, IrErrorKind::UnknownProp);
        assert_message(&errors, "instance prop `lable`");
    }

    #[test]
    fn variation_props_must_be_in_the_schema() {
        let source = r#"{ "ComponentRegistry": {
            "schema_version": "1.0.0",
            "components": {
                "tag": {
                    "props_schema": { "label": "string" },
                    "variations": {
                        "on": { "props": { "label": "a" } },
                        "off": { "props": { "colour": "red" } }
                    },
                    "root": { "id": "self", "type": "container" }
                }
            }
        } }"#;
        let doc = Document::from_json(source).unwrap();
        let errors = validate(&doc).unwrap_err();
        assert_eq!(errors.len(), 1, "{errors:#?}");
        assert_eq!(
            errors[0].path,
            vec!["components", "tag", "variations", "off"]
        );
        assert_message(&errors, "variation sets `colour`");
    }

    #[test]
    fn component_cycle_is_reported() {
        let source = r#"{ "ComponentRegistry": {
            "schema_version": "1.0.0",
            "components": {
                "a": { "props_schema": {}, "root": { "id": "self", "type": "b" } },
                "b": { "props_schema": {}, "root": { "id": "self", "type": "a" } }
            }
        } }"#;
        let doc = Document::from_json(source).unwrap();
        let errors = validate(&doc).unwrap_err();
        assert_message(&errors, "component cycle: a -> b -> a");
    }

    // -- step 7: states --------------------------------------------------

    #[test]
    fn states_are_interactive_only_and_names_must_match_the_type() {
        let errors = validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "box", "type": "container", "states": { "hover": { "background": "$color.a" } } },
                    { "id": "input", "type": "text_input", "states": { "pressed": { "background": "$color.a" } },
                      "a11y": { "label": "Email" } }
               ] }"#,
        ))
        .unwrap_err();
        assert_message(
            &errors,
            "`states` is only allowed on interactive primitives",
        );
        assert_message(&errors, "state `pressed` is not exposed by `text_input`");
    }

    // -- step 8: a11y and leaves ----------------------------------------

    #[test]
    fn interactive_primitives_require_an_a11y_label() {
        let errors = validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "b", "type": "button", "props": { "button": { "label": "Save" } } },
                    { "id": "c", "type": "checkbox", "props": { "checkbox": { "label": "News" } },
                      "a11y": { "label": " " } }
               ] }"#,
        ))
        .unwrap_err();
        assert_message(&errors, "`button` requires `a11y.label`");
        assert_message(&errors, "`a11y.label` must not be empty");
    }

    #[test]
    fn leaves_reject_children() {
        let errors = validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "t", "type": "text", "props": { "text": { "content": "x" } },
                      "children": [ { "id": "inner", "type": "text", "props": { "text": { "content": "y" } } } ] }
               ] }"#,
        ))
        .unwrap_err();
        assert_message(
            &errors,
            "`text` is a leaf and cannot have children (found 1)",
        );
    }

    // -- bindings, refs, options ----------------------------------------

    #[test]
    fn two_way_bindings_are_the_documented_combinations() {
        let source = r#"{ "Frame": {
            "schema_version": "1.0.0",
            "id": "probe",
            "theme": { "name": "brand", "mode": "light" },
            "viewport": { "preset": "desktop" },
            "state": { "form.email": { "type": "string", "default": "" } },
            "root": { "id": "root", "type": "page", "children": [
                { "id": "e", "type": "text_input", "bindings": { "value": "@form.email" },
                  "a11y": { "label": "Email" } }
            ] }
        } }"#;
        let doc = Document::from_json(source).unwrap();
        validate(&doc).unwrap_or_else(|e| panic!("{e:#?}"));

        let errors = validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "b", "type": "button", "bindings": { "value": "@form.x" },
                      "a11y": { "label": "Save" } },
                    { "id": "c", "type": "container", "bindings": { "colour": "@form.x" } }
               ] }"#,
        ))
        .unwrap_err();
        assert_message(&errors, "`value` is not a two-way binding of `button`");
        assert_message(&errors, "unknown binding target `colour`");
    }

    #[test]
    fn style_bindings_carry_data_driven_paint() {
        // The shape used by catalog.json rows: data alias -> style entry.
        // The frame declares the inline data the repeat iterates (scope
        // validation, Wave 3D1b B9/B10).
        let source = r#"{ "Frame": {
            "schema_version": "1.0.0",
            "id": "probe",
            "theme": { "name": "brand", "mode": "light" },
            "viewport": { "preset": "desktop" },
            "data": { "source": "inline", "value": { "rows": [] } },
            "root": { "id": "root", "type": "page", "children": [
                { "id": "row", "type": "container",
                  "bindings": { "style.background": "@r.bg", "style.color": "@r.fg" },
                  "repeat": { "over": "@data.rows", "as": "r", "key": "id" } }
            ] }
        } }"#;
        let doc = Document::from_json(source).unwrap();
        validate(&doc).unwrap_or_else(|e| panic!("{e:#?}"));

        let errors = validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "row", "type": "container", "bindings": { "value": "@form.x" },
                      "repeat": { "over": "data.rows", "as": "r", "key": "id" }, "visible": "maybe" }
               ] }"#,
        ))
        .unwrap_err();
        assert_message(&errors, "`repeat.over` must be a `@path` data ref");
        assert_message(
            &errors,
            "`visible` must be a `@path` state ref or `fn:name`",
        );
    }

    #[test]
    fn options_belong_to_select_and_are_shape_checked() {
        let errors = validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "box", "type": "container", "options": { "items": [ { "value": "a", "label": "A" } ] } },
                    { "id": "empty", "type": "select", "options": { "items": [] }, "a11y": { "label": "Pick" } },
                    { "id": "ref", "type": "select", "options": "plans", "a11y": { "label": "Pick" } },
                    { "id": "both", "type": "select", "a11y": { "label": "Pick" },
                      "options": { "over": "@data.x", "items": [ { "value": "a", "label": "A" } ],
                                   "as": "c", "value": "@c.code", "label": "@c.name" } }
               ] }"#,
        ))
        .unwrap_err();
        assert_message(&errors, "`options` is a `select` field");
        assert_message(&errors, "`options.items` must not be empty");
        assert_message(&errors, "`options` must be a `@path` data ref");
        assert_message(&errors, "`options` needs exactly one of `over` or `items`");
    }

    #[test]
    fn options_template_nodes_are_validated() {
        let errors = validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "sel", "type": "select", "a11y": { "label": "Country" },
                      "options": { "over": "@data.countries", "as": "c",
                                   "value": "@c.code", "label": "@c.name",
                                   "template": [
                                      { "id": "row", "type": "text", "props": { "text": { "content": "@c.name" } },
                                        "events": { "on_press": "x" } }
                                   ] } }
               ] }"#,
        ))
        .unwrap_err();
        assert_message(&errors, "`options.template` nodes cannot declare `events`");
    }

    #[test]
    fn refs_in_prop_position_are_scope_checked() {
        // Wave 3D1b B9/B10: a runtime ref in prop position resolves against
        // the enclosing scope — a repeat alias, a declared state path, or a
        // declared data name.
        let source = r#"{ "Frame": {
            "schema_version": "1.0.0",
            "id": "probe",
            "theme": { "name": "brand", "mode": "light" },
            "viewport": { "preset": "desktop" },
            "data": { "source": "inline", "value": { "rows": [] } },
            "state": { "form.title": { "type": "string", "default": "" } },
            "root": { "id": "root", "type": "page", "children": [
                { "id": "list", "type": "container",
                  "repeat": { "over": "@data.rows", "as": "row", "key": "id" },
                  "children": [
                    { "id": "t", "type": "text", "props": { "text": { "content": "@row.title" } } }
                  ] },
                { "id": "s", "type": "text", "props": { "text": { "content": "@form.title" } } }
            ] }
        } }"#;
        let doc = Document::from_json(source).unwrap();
        validate(&doc).unwrap_or_else(|e| panic!("{e:#?}"));

        // No enclosing alias `row` and no declared state path: error.
        let errors = validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "t", "type": "text", "props": { "text": { "content": "@row.title" } } }
               ] }"#,
        ))
        .unwrap_err();
        assert_message(&errors, "matches no enclosing repeat/options alias");
        assert!(errors.iter().any(|e| e.kind == IrErrorKind::BadBinding));

        // A malformed ref shape is still an error.
        let errors = validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "t", "type": "text", "props": { "text": { "content": "@row..title" } } }
               ] }"#,
        ))
        .unwrap_err();
        assert_message(&errors, "malformed `@` reference");
        assert!(errors.iter().any(|e| e.kind == IrErrorKind::BadBinding));
    }

    // -- B1: id uniqueness per body + encapsulation ----------------------

    #[test]
    fn duplicate_node_id_in_one_body_is_an_error() {
        let errors = validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "a", "type": "container" },
                    { "id": "b", "type": "container", "children": [ { "id": "a", "type": "text", "props": { "text": { "content": "x" } } } ] }
               ] }"#,
        ))
        .unwrap_err();
        assert!(errors.iter().any(|e| {
            e.kind == IrErrorKind::DuplicateId && e.message.contains("node id `a` is repeated")
        }));
        assert!(errors.iter().any(|e| e.path == vec!["root", "b", "a"]));
    }

    #[test]
    fn same_id_in_different_bodies_is_allowed() {
        // The frame root tree and each component body are separate id scopes.
        let source = r#"{ "Frame": {
            "schema_version": "1.0.0",
            "id": "probe",
            "theme": { "name": "brand", "mode": "light" },
            "viewport": { "preset": "desktop" },
            "components": {
                "card": { "props_schema": {},
                          "root": { "id": "root", "type": "container",
                                    "children": [ { "id": "body", "type": "text", "props": { "text": { "content": "x" } } } ] } }
            },
            "root": { "id": "root", "type": "page", "children": [
                { "id": "body", "type": "text", "props": { "text": { "content": "y" } } },
                { "id": "instance", "type": "card" }
            ] }
        } }"#;
        let doc = Document::from_json(source).unwrap();
        validate(&doc).unwrap_or_else(|e| panic!("{e:#?}"));
    }

    #[test]
    fn instance_inline_children_share_the_enclosing_body() {
        // A child of a component instance lives in the frame body: its id
        // collides with a sibling in that body.
        let source = r#"{ "Frame": {
            "schema_version": "1.0.0",
            "id": "probe",
            "theme": { "name": "brand", "mode": "light" },
            "viewport": { "preset": "desktop" },
            "components": {
                "card": { "props_schema": {}, "root": { "id": "self", "type": "container" } }
            },
            "root": { "id": "root", "type": "page", "children": [
                { "id": "dup", "type": "text", "props": { "text": { "content": "x" } } },
                { "id": "instance", "type": "card", "children": [
                    { "id": "dup", "type": "text", "props": { "text": { "content": "y" } } }
                ] }
            ] }
        } }"#;
        let doc = Document::from_json(source).unwrap();
        let errors = validate(&doc).unwrap_err();
        assert!(errors.iter().any(|e| e.kind == IrErrorKind::DuplicateId));
    }

    #[test]
    fn patch_referencing_a_component_definition_inner_id_is_dangling() {
        // `inner` exists only inside the `card` definition's body, not in the
        // frame root body: a frame-state override targeting it is dangling.
        let source = r#"{ "Frame": {
            "schema_version": "1.0.0",
            "id": "probe",
            "theme": { "name": "brand", "mode": "light" },
            "viewport": { "preset": "desktop" },
            "components": {
                "card": { "props_schema": {},
                          "root": { "id": "self", "type": "container",
                                    "children": [ { "id": "inner", "type": "text", "props": { "text": { "content": "x" } } } ] } }
            },
            "states": {
                "s": { "overrides": { "inner": { "style": { "opacity": 0.5 } } } }
            },
            "root": { "id": "root", "type": "page", "children": [
                { "id": "instance", "type": "card" }
            ] }
        } }"#;
        let doc = Document::from_json(source).unwrap();
        let errors = validate(&doc).unwrap_err();
        assert!(errors.iter().any(|e| {
            e.kind == IrErrorKind::DanglingRef
                && e.message.contains("patch targets node id `inner`")
        }));
    }

    #[test]
    fn state_layer_patch_targets_must_exist_in_the_same_body() {
        let errors = validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "btn", "type": "button", "props": { "button": { "label": "Save" } },
                      "a11y": { "label": "Save" },
                      "states": { "hover": { "style": { "opacity": 0.9 },
                                             "nodes": { "ghost": { "style": { "opacity": 0.5 } } } } } }
               ] }"#,
        ))
        .unwrap_err();
        assert!(errors.iter().any(|e| {
            e.kind == IrErrorKind::DanglingRef
                && e.message.contains("patch targets node id `ghost`")
        }));
    }

    #[test]
    fn anchors_must_reference_ids_in_the_same_body() {
        let errors = validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "ov", "type": "overlay", "props": { "overlay": { "anchor": "missing" } } }
               ] }"#,
        ))
        .unwrap_err();
        assert!(errors.iter().any(|e| {
            e.kind == IrErrorKind::DanglingRef
                && e.message
                    .contains("overlay `anchor` targets node id `missing`")
        }));

        // A valid anchor resolves.
        validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "trigger", "type": "button", "props": { "button": { "label": "Open" } },
                      "a11y": { "label": "Open" } },
                    { "id": "ov", "type": "overlay", "props": { "overlay": { "anchor": "trigger" } } }
               ] }"#,
        ))
        .unwrap_or_else(|e| panic!("{e:#?}"));
    }

    // -- B2: previously unvalidated surfaces ------------------------------

    #[test]
    fn patch_props_tag_must_match_the_target_type() {
        let source = r#"{ "Frame": {
            "schema_version": "1.0.0",
            "id": "probe",
            "theme": { "name": "brand", "mode": "light" },
            "viewport": { "preset": "desktop" },
            "breakpoints": [
                { "max": 600, "overrides": { "t": { "props": { "button": { "label": "x" } } } } }
            ],
            "root": { "id": "root", "type": "page", "children": [
                { "id": "t", "type": "text", "props": { "text": { "content": "x" } } }
            ] }
        } }"#;
        let errors = findings(source);
        assert!(errors.iter().any(|e| {
            e.kind == IrErrorKind::BadPatch && e.message.contains("patch props are tagged `button`")
        }));
        // A matching tag validates.
        let ok = r#"{ "Frame": {
            "schema_version": "1.0.0",
            "id": "probe",
            "theme": { "name": "brand", "mode": "light" },
            "viewport": { "preset": "desktop" },
            "breakpoints": [
                { "max": 600, "overrides": { "t": { "props": { "text": { "content": "y" } } } } }
            ],
            "root": { "id": "root", "type": "page", "children": [
                { "id": "t", "type": "text", "props": { "text": { "content": "x" } } }
            ] }
        } }"#;
        assert_valid(&findings(ok));
    }

    #[test]
    fn patch_props_on_a_component_target_are_checked_against_its_schema() {
        let source = r#"{ "Frame": {
            "schema_version": "1.0.0",
            "id": "probe",
            "theme": { "name": "brand", "mode": "light" },
            "viewport": { "preset": "desktop" },
            "components": {
                "card": { "props_schema": { "title": "string" },
                          "root": { "id": "self", "type": "container" } }
            },
            "states": {
                "s": { "overrides": {
                    "instance": { "props": { "title": "New", "bogus": 1 } }
                } }
            },
            "root": { "id": "root", "type": "page", "children": [
                { "id": "instance", "type": "card" }
            ] }
        } }"#;
        let errors = findings(source);
        assert!(errors.iter().any(|e| {
            e.kind == IrErrorKind::BadPatch && e.message.contains("patch prop `bogus`")
        }));
        assert!(
            !errors
                .iter()
                .any(|e| e.message.contains("patch prop `title`"))
        );
    }

    #[test]
    fn holes_inside_patches_are_checked_against_the_component_schema() {
        let source = r#"{ "ComponentRegistry": {
            "schema_version": "1.0.0",
            "components": {
                "card": {
                    "props_schema": { "title": "string" },
                    "root": { "id": "self", "type": "container", "children": [
                        { "id": "t", "type": "text", "props": { "text": { "content": "x" } },
                          "states": { "hover": { "style": { "opacity": 1 },
                                                 "nodes": { "t": { "props": { "text": { "content": "@props.titel" } } } } } } }
                    ] }
                }
            }
        } }"#;
        let errors = findings(source);
        // The patch targets `t` (exists); its hole `@props.titel` is undeclared.
        assert!(errors.iter().any(|e| {
            e.kind == IrErrorKind::UndeclaredHole && e.message.contains("@props.titel")
        }));
    }

    #[test]
    fn frame_state_keys_must_be_declared_state_vars() {
        let source = r#"{ "Frame": {
            "schema_version": "1.0.0",
            "id": "probe",
            "theme": { "name": "brand", "mode": "light" },
            "viewport": { "preset": "desktop" },
            "state": { "form.email": { "type": "string", "default": "" } },
            "states": {
                "s": { "state": { "form.email": "a", "form.typo": "b" } }
            },
            "root": { "id": "root", "type": "page" }
        } }"#;
        let errors = findings(source);
        assert!(errors.iter().any(|e| {
            e.kind == IrErrorKind::BadState
                && e.message.contains("frame state `s` sets `form.typo`")
        }));
        assert!(!errors.iter().any(|e| e.message.contains("`form.email`")));
    }

    #[test]
    fn state_var_kind_vocabulary_and_default_match_are_enforced() {
        let source = r#"{ "Frame": {
            "schema_version": "1.0.0",
            "id": "probe",
            "theme": { "name": "brand", "mode": "light" },
            "viewport": { "preset": "desktop" },
            "state": {
                "a": { "type": "string", "default": "" },
                "b": { "type": "number", "default": 1.5 },
                "c": { "type": "bool", "default": true },
                "d": { "type": "boolean", "default": true },
                "e": { "type": "string", "default": 5 }
            },
            "root": { "id": "root", "type": "page" }
        } }"#;
        let errors = findings(source);
        assert!(errors.iter().any(|e| {
            e.kind == IrErrorKind::BadState
                && e.message
                    .contains("state var `d` has unknown kind `boolean`")
        }));
        assert!(errors.iter().any(|e| {
            e.kind == IrErrorKind::TypeMismatch
                && e.message.contains("state var `e` declares kind `string`")
        }));
        assert!(!errors.iter().any(|e| e.message.contains("state var `a`")));
        assert!(!errors.iter().any(|e| e.message.contains("state var `b`")));
        assert!(!errors.iter().any(|e| e.message.contains("state var `c`")));
    }

    #[test]
    fn frame_data_source_contract_is_enforced() {
        let frame = |data: &str| {
            format!(
                r#"{{ "Frame": {{ "schema_version": "1.0.0", "id": "probe",
                    "theme": {{ "name": "brand", "mode": "light" }},
                    "viewport": {{ "preset": "desktop" }},
                    "data": {data},
                    "root": {{ "id": "root", "type": "page" }} }} }}"#
            )
        };
        // Valid combinations.
        assert_valid(&findings(&frame(
            r#"{ "source": "inline", "value": { "rows": [] } }"#,
        )));
        assert_valid(&findings(&frame(
            r#"{ "source": "mock", "fixtures": "fixtures/users.json", "schema": "schemas/user.json" }"#,
        )));
        assert_valid(&findings(&frame(
            r#"{ "source": "api", "endpoint": "https://api.example.dev/users" }"#,
        )));
        // Violations.
        let errors = findings(&frame(r#"{ "source": "inline" }"#));
        assert_message(
            &errors,
            "`data.source` is `inline` but `data.value` is missing",
        );
        let errors = findings(&frame(
            r#"{ "source": "mock", "fixtures": "f.json", "endpoint": "e" }"#,
        ));
        assert_message(
            &errors,
            "`data.source` is `mock`: `endpoint` belongs to `api`",
        );
        let errors = findings(&frame(r#"{ "source": "api", "value": 1 }"#));
        assert_message(
            &errors,
            "`data.source` is `api` but `data.endpoint` is missing",
        );
        assert_message(
            &errors,
            "`data.source` is `api`: `value` belongs to `inline`",
        );
        let errors = findings(&frame(r#"{ "source": "blob", "value": 1 }"#));
        assert_message(&errors, "unknown `data.source` `blob`");
    }

    #[test]
    fn node_class_names_must_be_declared_in_the_frame() {
        let source = r#"{ "Frame": {
            "schema_version": "1.0.0",
            "id": "probe",
            "theme": { "name": "brand", "mode": "light" },
            "viewport": { "preset": "desktop" },
            "classes": { "btn": { "style": { "opacity": 1 } } },
            "root": { "id": "root", "type": "page", "children": [
                { "id": "a", "type": "container", "class": ["btn"] },
                { "id": "b", "type": "container", "class": ["nope"] }
            ] }
        } }"#;
        let errors = findings(source);
        assert!(errors.iter().any(|e| {
            e.kind == IrErrorKind::DanglingRef && e.message.contains("class `nope` is not declared")
        }));
        assert!(!errors.iter().any(|e| e.message.contains("class `btn`")));
    }

    #[test]
    fn grid_layout_requires_columns() {
        let errors = validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "g", "type": "container", "props": { "container": { "layout": "grid" } } }
               ] }"#,
        ))
        .unwrap_err();
        assert!(errors.iter().any(|e| {
            e.kind == IrErrorKind::MissingRequiredProp
                && e.message
                    .contains("`layout` is `grid` but `columns` is not declared")
        }));
        validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "g", "type": "container", "props": { "container": { "layout": "grid",
                      "columns": [ { "track": "fill" } ] } } }
               ] }"#,
        ))
        .unwrap_or_else(|e| panic!("{e:#?}"));
    }

    #[test]
    fn position_is_only_valid_inside_a_stack_parent() {
        // Outside a stack parent.
        let errors = validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "c", "type": "container", "props": { "container": { "layout": "column" } },
                      "children": [
                          { "id": "kid", "type": "container",
                            "props": { "container": { "position": { "anchor": "c" } } } }
                      ] }
               ] }"#,
        ))
        .unwrap_err();
        assert_message(
            &errors,
            "prop `position` is only valid inside a `layout: \"stack\"` parent",
        );

        // Inside a stack parent, with a same-body anchor: valid.
        validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "s", "type": "container", "props": { "container": { "layout": "stack" } },
                      "children": [
                          { "id": "base", "type": "container" },
                          { "id": "kid", "type": "container",
                            "props": { "container": { "position": { "anchor": "base", "offset": { "x": 1, "y": 2 } } } } }
                      ] }
               ] }"#,
        ))
        .unwrap_or_else(|e| panic!("{e:#?}"));

        // On the body root: no parent exists.
        let errors = validate(&frame_with_root(
            r#"{ "id": "root", "type": "page",
                  "props": { "page": { "position": { "offset": { "x": 0, "y": 0 } } } } }"#,
        ))
        .unwrap_err();
        assert_message(&errors, "the body root has no parent");
    }

    // -- grid child placement (`span`) -------------------------------------

    #[test]
    fn span_is_only_valid_inside_a_grid_parent() {
        // Outside a grid parent.
        let errors = validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "c", "type": "container", "props": { "container": { "layout": "column" } },
                      "children": [
                          { "id": "kid", "type": "container",
                            "props": { "container": { "span": [1, 1] } } }
                      ] }
               ] }"#,
        ))
        .unwrap_err();
        assert_message(
            &errors,
            "prop `span` is only valid inside a `layout: \"grid\"` parent",
        );

        // Inside a grid parent: valid — on a box child and on a leaf child
        // (every primitive accepts the prop), null element included.
        validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "g", "type": "container", "props": { "container": { "layout": "grid",
                      "columns": [ { "track": "fill" }, { "track": "fill" } ] } },
                      "children": [
                          { "id": "kid", "type": "container",
                            "props": { "container": { "span": [2, 1] } } },
                          { "id": "leaf", "type": "text",
                            "props": { "text": { "content": "x", "span": [null, 2] } } }
                      ] }
               ] }"#,
        ))
        .unwrap_or_else(|e| panic!("{e:#?}"));

        // On the body root: no parent exists.
        let errors = validate(&frame_with_root(
            r#"{ "id": "root", "type": "page",
                  "props": { "page": { "span": [1, 1] } } }"#,
        ))
        .unwrap_err();
        assert_message(&errors, "the body root has no parent");
    }

    #[test]
    fn span_on_an_overlay_or_with_repeat_is_an_error() {
        // Overlay: escapes the flow, consumes no grid cell.
        let errors = validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "g", "type": "container", "props": { "container": { "layout": "grid",
                      "columns": [ { "track": "fill" } ] } },
                      "children": [
                          { "id": "ov", "type": "overlay",
                            "props": { "overlay": { "span": [1, 1] } } }
                      ] }
               ] }"#,
        ))
        .unwrap_err();
        assert_message(&errors, "prop `span` is not valid on an `overlay` node");

        // Repeat: every instance would claim the same cell.
        let errors = validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "g", "type": "container", "props": { "container": { "layout": "grid",
                      "columns": [ { "track": "fill" } ] } },
                      "children": [
                          { "id": "r", "type": "container",
                            "props": { "container": { "span": [1, 1] } },
                            "repeat": { "over": "@data.rows", "as": "row", "key": "id" } }
                      ] }
               ] }"#,
        ))
        .unwrap_err();
        assert_message(&errors, "prop `span` cannot be combined with `repeat`");
    }

    #[test]
    fn span_out_of_range_and_conflicting_spans_are_hard_errors() {
        // Column beyond the declared track count.
        let errors = validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "g", "type": "container", "props": { "container": { "layout": "grid",
                      "columns": [ { "track": "fill" }, { "track": "fill" } ] } },
                      "children": [
                          { "id": "kid", "type": "container",
                            "props": { "container": { "span": [3, 1] } } }
                      ] }
               ] }"#,
        ))
        .unwrap_err();
        assert_message(
            &errors,
            "span column 3 exceeds the grid's 2 declared column(s)",
        );

        // Two children claiming the same cell.
        let errors = validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "g", "type": "container", "props": { "container": { "layout": "grid",
                      "columns": [ { "track": "fill" }, { "track": "fill" } ] } },
                      "children": [
                          { "id": "a", "type": "container",
                            "props": { "container": { "span": [1, 1] } } },
                          { "id": "b", "type": "container",
                            "props": { "container": { "span": [1, 1] } } }
                      ] }
               ] }"#,
        ))
        .unwrap_err();
        assert_message(&errors, "conflicts with another child's explicit span");

        // A row claimed by more children than the grid has columns.
        let errors = validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "g", "type": "container", "props": { "container": { "layout": "grid",
                      "columns": [ { "track": "fill" }, { "track": "fill" } ] } },
                      "children": [
                          { "id": "a", "type": "container",
                            "props": { "container": { "span": [null, 1] } } },
                          { "id": "b", "type": "container",
                            "props": { "container": { "span": [null, 1] } } },
                          { "id": "c", "type": "container",
                            "props": { "container": { "span": [null, 1] } } }
                      ] }
               ] }"#,
        ))
        .unwrap_err();
        assert_message(&errors, "span row 1 is already fully occupied");

        // Partial spans that fit around each other: valid.
        validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "g", "type": "container", "props": { "container": { "layout": "grid",
                      "columns": [ { "track": "fill" }, { "track": "fill" } ] } },
                      "children": [
                          { "id": "a", "type": "container",
                            "props": { "container": { "span": [2, null] } } },
                          { "id": "b", "type": "container",
                            "props": { "container": { "span": [null, 2] } } },
                          { "id": "c", "type": "container" }
                      ] }
               ] }"#,
        ))
        .unwrap_or_else(|e| panic!("{e:#?}"));
    }

    #[test]
    fn span_on_an_auto_fit_grid_is_a_hard_error() {
        // A single adaptive track resolves its column count from the
        // available width at layout time: span can be neither validated nor
        // honored there.
        let errors = validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "g", "type": "container", "props": { "container": { "layout": "grid",
                      "columns": [ { "track": "adaptive", "min": 120 } ] } },
                      "children": [
                          { "id": "kid", "type": "container",
                            "props": { "container": { "span": [1, 1] } } }
                      ] }
               ] }"#,
        ))
        .unwrap_err();
        assert_message(&errors, "prop `span` is not valid on an auto-fit grid");

        // A multi-track list containing an adaptive track is declaration-
        // authoritative (the column count is the track count): span valid.
        validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "g", "type": "container", "props": { "container": { "layout": "grid",
                      "columns": [ { "track": "fixed", "value": 160 },
                                   { "track": "adaptive", "min": 120 } ] } },
                      "children": [
                          { "id": "kid", "type": "container",
                            "props": { "container": { "span": [2, 1] } } }
                      ] }
               ] }"#,
        ))
        .unwrap_or_else(|e| panic!("{e:#?}"));
    }

    #[test]
    fn span_checks_skip_unresolved_spans_and_are_visibility_blind() {
        // A ref span is unresolved at validation time: the parent-context
        // and placement checks skip it (the renderer resolves it at render
        // time). The state var is declared, so the ref itself is in scope.
        let source = r#"{ "Frame": {
            "schema_version": "1.0.0", "id": "probe",
            "theme": { "name": "brand", "mode": "light" },
            "viewport": { "preset": "desktop" },
            "state": { "ui.cell": { "type": "string", "default": "[1, 1]" } },
            "root": { "id": "root", "type": "page", "children": [
                { "id": "c", "type": "container", "props": { "container": { "layout": "column" } },
                  "children": [
                      { "id": "kid", "type": "container",
                        "props": { "container": { "span": "@ui.cell" } } }
                  ] }
            ] }
        } }"#;
        validate(&Document::from_json(source).unwrap()).unwrap_or_else(|e| panic!("{e:#?}"));

        // Visibility-blind: a child carrying a `visible` prop still
        // participates in the conflict checks (visibility is runtime state).
        let source = r#"{ "Frame": {
            "schema_version": "1.0.0", "id": "probe",
            "theme": { "name": "brand", "mode": "light" },
            "viewport": { "preset": "desktop" },
            "state": { "ui.hide": { "type": "bool", "default": false } },
            "root": { "id": "root", "type": "page", "children": [
                { "id": "g", "type": "container", "props": { "container": { "layout": "grid",
                  "columns": [ { "track": "fill" } ] } },
                  "children": [
                      { "id": "a", "type": "container", "visible": "@ui.hide",
                        "props": { "container": { "span": [1, 1] } } },
                      { "id": "b", "type": "container",
                        "props": { "container": { "span": [1, 1] } } }
                  ] }
            ] }
        } }"#;
        let errors = validate(&Document::from_json(source).unwrap()).unwrap_err();
        assert_message(&errors, "conflicts with another child's explicit span");
    }

    #[test]
    fn span_is_not_instance_placement_geometry() {
        // Instance props are IrValue trees, which cannot represent the span
        // shape's null elements: `span` is not placement geometry, so an
        // instance prop of that name is rejected unless props_schema
        // declares it.
        let source = r#"{ "Frame": {
            "schema_version": "1.0.0", "id": "probe",
            "theme": { "name": "brand", "mode": "light" },
            "viewport": { "preset": "desktop" },
            "components": {
                "tag": { "props_schema": { "label": "string" },
                         "root": { "id": "self", "type": "container" } }
            },
            "root": { "id": "root", "type": "page", "children": [
                { "id": "g", "type": "container", "props": { "container": { "layout": "grid",
                  "columns": [ { "track": "fill" } ] } },
                  "children": [
                      { "id": "inst", "type": "tag",
                        "props": { "label": "a", "span": [1, 1] } }
                  ] }
            ] }
        } }"#;
        let errors = validate(&Document::from_json(source).unwrap()).unwrap_err();
        assert_eq!(errors[0].kind, IrErrorKind::UnknownProp);
        assert_message(&errors, "instance prop `span`");
    }

    #[test]
    fn wrap_is_only_valid_on_row_and_column_layouts() {
        let errors = validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "g", "type": "container", "props": { "container": { "layout": "grid",
                      "columns": [ { "track": "fill" } ], "wrap": true } } }
               ] }"#,
        ))
        .unwrap_err();
        assert_message(
            &errors,
            "prop `wrap` is only valid on `row`/`column` layouts",
        );

        validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "r", "type": "container", "props": { "container": { "layout": "row", "wrap": true } } }
               ] }"#,
        ))
        .unwrap_or_else(|e| panic!("{e:#?}"));
    }

    #[test]
    fn radio_groups_bind_one_state_path() {
        // Both cases declare the state paths the bindings reference (scope
        // validation, Wave 3D1b B9/B10).
        let source = |second_path: &str| {
            format!(
                r#"{{ "Frame": {{
                    "schema_version": "1.0.0",
                    "id": "probe",
                    "theme": {{ "name": "brand", "mode": "light" }},
                    "viewport": {{ "preset": "desktop" }},
                    "state": {{
                        "form.plan": {{ "type": "string", "default": "a" }},
                        "form.other": {{ "type": "string", "default": "b" }}
                    }},
                    "root": {{ "id": "root", "type": "page", "children": [
                        {{ "id": "r1", "type": "radio", "props": {{ "radio": {{ "group": "plan", "value": "a" }} }},
                          "bindings": {{ "value": "@form.plan" }}, "a11y": {{ "label": "A" }} }},
                        {{ "id": "r2", "type": "radio", "props": {{ "radio": {{ "group": "plan", "value": "b" }} }},
                          "bindings": {{ "value": "{second_path}" }}, "a11y": {{ "label": "B" }} }}
                   ] }} }} }}"#
            )
        };
        let errors = validate(&Document::from_json(&source("@form.other")).unwrap()).unwrap_err();
        assert!(errors.iter().any(|e| {
            e.kind == IrErrorKind::BadState
                && e.message
                    .contains("radio group `plan` binds different state paths")
        }));

        // Same group, same path: valid.
        validate(&Document::from_json(&source("@form.plan")).unwrap())
            .unwrap_or_else(|e| panic!("{e:#?}"));
    }

    #[test]
    fn spacing_props_must_reference_the_space_token_group() {
        let errors = validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "c", "type": "container", "props": { "container": { "gap": "$color.primary" } } }
               ] }"#,
        ))
        .unwrap_err();
        assert!(errors.iter().any(|e| {
            e.kind == IrErrorKind::TypeMismatch
                && e.message
                    .contains("prop `gap` must reference the `$space.*` token group")
        }));

        validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "c", "type": "container", "props": { "container": {
                        "gap": "$space.2", "padding": ["$space.1", "$space.2"], "margin": "$space.4",
                        "row_gap": "$space.1", "col_gap": "$space.3" } } }
               ] }"#,
        ))
        .unwrap_or_else(|e| panic!("{e:#?}"));
    }

    #[test]
    fn non_finite_floats_are_rejected_in_ir_value_trees() {
        let mut doc = frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "c", "type": "container", "style": { "opacity": 0.5 } }
               ] }"#,
        );
        let Document::Frame(frame) = &mut doc else {
            panic!("expected Frame");
        };
        // Programmatically built: JSON could never carry this.
        frame.root.children[0].style.opacity = Some(IrValue::Float(f64::NAN));
        let errors = validate_in(&doc, &ValidationContext::default());
        assert!(
            errors.iter().any(|e| {
                e.kind == IrErrorKind::BadData && e.message.contains("non-finite float")
            })
        );

        // A finite float validates.
        let Document::Frame(frame) = &mut doc else {
            panic!("expected Frame");
        };
        frame.root.children[0].style.opacity = Some(IrValue::Float(0.5));
        assert_valid(&validate_in(&doc, &ValidationContext::default()));
    }

    #[test]
    fn select_option_values_must_match_the_bound_state_kind() {
        let source = r#"{ "Frame": {
            "schema_version": "1.0.0",
            "id": "probe",
            "theme": { "name": "brand", "mode": "light" },
            "viewport": { "preset": "desktop" },
            "state": { "form.count": { "type": "number", "default": 0 } },
            "root": { "id": "root", "type": "page", "children": [
                { "id": "sel", "type": "select", "a11y": { "label": "Count" },
                  "bindings": { "value": "@form.count" },
                  "options": { "items": [ { "value": 1, "label": "One" },
                                         { "value": "two", "label": "Two" } ] } }
            ] }
        } }"#;
        let errors = findings(source);
        assert!(errors.iter().any(|e| {
            e.kind == IrErrorKind::TypeMismatch
                && e.message.contains(
                    "does not match the kind `number` of the bound state var `form.count`",
                )
        }));
        // One error per mismatched item, none for the matching one.
        assert_eq!(
            errors
                .iter()
                .filter(|e| e.kind == IrErrorKind::TypeMismatch)
                .count(),
            1
        );

        // Undeclared binding target: the scope validation (Wave 3D1b B9/B10)
        // reports it; the option type check itself skips.
        let source = r#"{ "Frame": {
            "schema_version": "1.0.0",
            "id": "probe",
            "theme": { "name": "brand", "mode": "light" },
            "viewport": { "preset": "desktop" },
            "root": { "id": "root", "type": "page", "children": [
                { "id": "sel", "type": "select", "a11y": { "label": "Count" },
                  "bindings": { "value": "@form.unknown" },
                  "options": { "items": [ { "value": "x", "label": "X" } ] } }
            ] }
        } }"#;
        let findings = findings(source);
        assert_message(&findings, "`@form.unknown`");
        assert!(
            !findings.iter().any(|e| e.kind == IrErrorKind::TypeMismatch),
            "{findings:#?}"
        );
    }

    // -- B8: ValidationContext + token resolution -------------------------

    fn test_themes() -> ThemeSet {
        let base = Theme {
            schema_version: Some(SchemaVersion("1.0.0".into())),
            name: "brand".into(),
            mode: "light".into(),
            extends: None,
            description: None,
            groups: BTreeMap::from([(
                "color".into(),
                TokenGroup {
                    type_: None,
                    tokens: BTreeMap::from([(
                        "primary".into(),
                        TokenLeaf {
                            type_: None,
                            value: IrValue::Str("#4f46e5".into()),
                            description: None,
                        },
                    )]),
                },
            )]),
        };
        ThemeSet::new(&[base]).unwrap()
    }

    fn ctx_with_themes() -> ValidationContext {
        ValidationContext {
            components: ProjectComponents::new(),
            themes: Some(test_themes()),
        }
    }

    #[test]
    fn token_refs_resolve_when_themes_are_loaded() {
        let doc = frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "c", "type": "container", "style": { "background": "$color.primary" } }
               ] }"#,
        );
        assert_valid(&validate_in(&doc, &ctx_with_themes()));

        let doc = frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "c", "type": "container", "style": { "background": "$color.missing" } }
               ] }"#,
        );
        let errors = validate_in(&doc, &ctx_with_themes());
        assert!(errors.iter().any(|e| {
            e.kind == IrErrorKind::UnresolvedRef
                && e.severity == Severity::Error
                && e.message
                    .contains("token ref `$color.missing` does not resolve")
        }));

        // Without themes the same document is shape-check-only: no findings.
        assert_valid(&validate_in(&doc, &ValidationContext::default()));
    }

    #[test]
    fn frame_theme_ref_must_resolve_to_a_loaded_mode() {
        let source = r#"{ "Frame": {
            "schema_version": "1.0.0",
            "id": "probe",
            "theme": { "name": "brand", "mode": "dark" },
            "viewport": { "preset": "desktop" },
            "root": { "id": "root", "type": "page" }
        } }"#;
        let doc = Document::from_json(source).unwrap();
        let errors = validate_in(&doc, &ctx_with_themes());
        assert!(errors.iter().any(|e| {
            e.kind == IrErrorKind::UnresolvedRef
                && e.message
                    .contains("frame theme `brand` mode `dark` is not loaded")
        }));
        // Without themes: no theme-context checks at all.
        assert_valid(&validate_in(&doc, &ValidationContext::default()));
    }

    #[test]
    fn registries_carry_no_theme_context() {
        // Even with themes loaded, a registry's token refs are not resolved
        // (they resolve at the using frame).
        let source = r#"{ "ComponentRegistry": {
            "schema_version": "1.0.0",
            "components": {
                "card": { "props_schema": {},
                          "root": { "id": "self", "type": "container",
                                    "style": { "background": "$color.missing" } } }
            }
        } }"#;
        let doc = Document::from_json(source).unwrap();
        assert_valid(&validate_in(&doc, &ctx_with_themes()));
    }

    // -- E1: schema-version gate ------------------------------------------

    #[test]
    fn schema_version_gate_accepts_rejects_by_major() {
        let frame = |version: &str| {
            format!(
                r#"{{ "Frame": {{ "schema_version": "{version}", "id": "probe",
                    "theme": {{ "name": "brand", "mode": "light" }},
                    "viewport": {{ "preset": "desktop" }},
                    "root": {{ "id": "root", "type": "page" }} }} }}"#
            )
        };
        // Malformed semver.
        let errors = findings(&frame("1.0"));
        assert!(errors.iter().any(|e| {
            e.kind == IrErrorKind::BadVersion && e.message.contains("must be semver")
        }));
        // Newer major.
        let errors = findings(&frame("2.0.0"));
        assert!(errors.iter().any(|e| {
            e.kind == IrErrorKind::BadVersion
                && e.message.contains("newer than the supported major 1")
        }));
        // Older major: no migration path yet.
        let errors = findings(&frame("0.9.0"));
        assert!(errors.iter().any(|e| {
            e.kind == IrErrorKind::BadVersion
                && e.message.contains("no migration path registered yet")
        }));
        // Minor/patch differences within the supported major: additive, OK.
        assert_valid(&findings(&frame(CURRENT_SCHEMA_VERSION)));
        assert_valid(&findings(&frame("1.2.3")));
        assert_valid(&findings(&frame("1.0.1")));
    }

    // -- envelope checks -------------------------------------------------

    #[test]
    fn schema_version_semver_shape_is_checked() {
        let source = r#"{ "Frame": {
            "schema_version": "1.0",
            "id": "probe",
            "theme": { "name": "brand", "mode": "light" },
            "viewport": { "preset": "desktop" },
            "root": { "id": "root", "type": "page" }
        } }"#;
        let doc = Document::from_json(source).unwrap();
        let errors = validate(&doc).unwrap_err();
        assert_message(&errors, "`schema_version` must be semver");
        // Unknown viewport presets are parse errors (ViewportPreset is a
        // closed enum), so no preset assertion lives here anymore.
        assert!(Document::from_json(&source.replace("\"desktop\"", "\"watch\"")).is_err());
    }

    #[test]
    fn board_placements_are_checked() {
        let source = r#"{ "Board": {
            "schema_version": "1.0.0",
            "meta": { "id": "main" },
            "parent": { "project": "app" },
            "layout": "flex",
            "frames": [
                { "id": "one", "frame": "frames/a.json", "position": { "x": 0, "y": 0 } },
                { "id": "one", "frame": "", "position": { "x": 0, "y": 0 }, "viewport": { "preset": "desktop" } }
            ]
        } }"#;
        let doc = Document::from_json(source).unwrap();
        let errors = validate(&doc).unwrap_err();
        assert_message(&errors, "only `absolute` is supported");
        assert_message(&errors, "placement id is repeated");
        assert_message(&errors, "placement needs a `frame` reference");
    }

    #[test]
    fn project_envelope_fields_are_checked() {
        let source = r#"{ "Project": {
            "schema_version": "1.0.0",
            "meta": { "id": "  ", "name": "App", "author": "a", "created": "c", "updated": "u" },
            "defaults": { "theme": "brand", "mode": "light" },
            "boards": [],
            "components_dir": "  ",
            "assets_root": "assets"
        } }"#;
        let doc = Document::from_json(source).unwrap();
        let errors = validate(&doc).unwrap_err();
        assert_message(
            &errors,
            "`components_dir` must name the project component directory",
        );
        assert_message(&errors, "`boards` must list at least one board document");
        assert_message(&errors, "`meta.id` must not be empty");
    }

    #[test]
    fn zero_size_viewport_is_rejected() {
        let source = r#"{ "Frame": {
            "schema_version": "1.0.0",
            "id": "probe",
            "theme": { "name": "brand", "mode": "light" },
            "viewport": { "width": 0, "height": 900 },
            "root": { "id": "root", "type": "page" }
        } }"#;
        let doc = Document::from_json(source).unwrap();
        let errors = validate(&doc).unwrap_err();
        assert_message(&errors, "viewport size must be non-zero");
    }

    #[test]
    fn node_envelope_shape_errors_carry_the_node_path() {
        let errors = validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "  ", "type": "container",
                      "repeat": { "over": "@data.rows", "as": "  ", "key": "id" },
                      "a11y": { "label": "Rows", "role": "  " } }
               ] }"#,
        ))
        .unwrap_err();
        assert_message(&errors, "node id must not be empty");
        assert_message(&errors, "`repeat.as` must name the loop variable");
        assert_message(&errors, "`a11y.role` must not be empty when present");
    }

    #[test]
    fn event_values_are_fn_names_or_component_holes() {
        // Bare fn names validate in any body.
        validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "b", "type": "button", "props": { "button": { "label": "Save" } },
                      "a11y": { "label": "Save" }, "events": { "on_press": "save_form" } }
               ] }"#,
        ))
        .unwrap();

        // An `@events.x` hole outside a component body is an error (Wave 3D1b
        // B9/B10): holes are only filled inside component bodies.
        let errors = validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "c", "type": "checkbox", "props": { "checkbox": { "label": "News" } },
                      "a11y": { "label": "News" }, "events": { "on_change": "@events.on_change" } }
               ] }"#,
        ))
        .unwrap_err();
        assert_message(&errors, "`@events.on_change` hole outside a component body");

        // Inside a component body the hole must be declared in `events`.
        let source = r#"{ "ComponentRegistry": {
            "schema_version": "1.0.0",
            "components": {
                "toggle": {
                    "props_schema": {},
                    "events": { "on_change": "The new checked value." },
                    "root": { "id": "self", "type": "checkbox",
                              "props": { "checkbox": { "label": "News" } },
                              "a11y": { "label": "News" },
                              "events": { "on_change": "@events.on_change" } }
                },
                "broken": {
                    "props_schema": {},
                    "root": { "id": "self", "type": "checkbox",
                              "props": { "checkbox": { "label": "News" } },
                              "a11y": { "label": "News" },
                              "events": { "on_change": "@events.on_toggle" } }
                }
            }
        } }"#;
        let doc = Document::from_json(source).unwrap();
        let findings = validate_in(&doc, &ValidationContext::default());
        assert!(
            !findings
                .iter()
                .any(|e| e.message.contains("on_change` hole")
                    || e.message.contains("@events.on_change` is not declared")),
            "{findings:#?}"
        );
        assert_message(
            &findings,
            "`@events.on_toggle` is not declared in the component's `events`",
        );

        // The `fn:` prefix belongs to visibility/validator refs, not events.
        let errors = validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "b", "type": "button", "props": { "button": { "label": "Save" } },
                      "a11y": { "label": "Save" }, "events": { "on_press": "fn:save_form" } }
               ] }"#,
        ))
        .unwrap_err();
        assert_message(
            &errors,
            "event value must be a Rhai fn name or an `@events.x` hole",
        );
        assert!(errors.iter().any(|e| e.kind == IrErrorKind::BadEventRef));
    }

    #[test]
    fn options_mappings_must_be_refs() {
        let errors = validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "sel", "type": "select", "a11y": { "label": "Pick" },
                      "options": { "over": "@data.x", "as": "c", "value": "c.code", "label": "@c.name" } },
                    { "id": "sel2", "type": "select", "a11y": { "label": "Pick" },
                      "options": { "over": "@data.x", "as": "  ", "value": "@c.code", "label": "@c.name" } }
               ] }"#,
        ))
        .unwrap_err();
        assert_message(&errors, "`options.value` must be a `@path` ref");
        assert_message(&errors, "`options.as` must name the loop variable");
    }

    #[test]
    fn options_template_nodes_reject_repeat() {
        let errors = validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "sel", "type": "select", "a11y": { "label": "Country" },
                      "options": { "over": "@data.countries", "as": "c", "value": "@c.code", "label": "@c.name",
                                   "template": [
                                      { "id": "row", "type": "text", "props": { "text": { "content": "@c.name" } },
                                        "repeat": { "over": "@data.x", "as": "r", "key": "id" } }
                                   ] } }
               ] }"#,
        ))
        .unwrap_err();
        assert_message(&errors, "`options.template` nodes cannot declare `repeat`");
    }

    #[test]
    fn error_display_includes_the_kind_and_severity() {
        let error = IrError::new(
            &["root".into(), "title".into()],
            IrErrorKind::BadData,
            "boom",
        );
        assert_eq!(error.to_string(), "root/title: [BadData] boom");
        assert_eq!(
            IrError::new(&[], IrErrorKind::BadData, "boom").to_string(),
            "[document]: [BadData] boom"
        );
        let warning = IrError::warning(
            &["components".into(), "0".into()],
            IrErrorKind::UnresolvedRef,
            "boom",
        );
        assert_eq!(
            warning.to_string(),
            "components/0: [warning:UnresolvedRef] boom"
        );
    }

    // -- B9/B10: `@`-ref scope validation ---------------------------------

    /// A frame source with declared state, inline map data and a root tree.
    fn scoped_frame(root_json: &str) -> Document {
        let source = format!(
            r#"{{ "Frame": {{
                "schema_version": "1.0.0",
                "id": "probe",
                "theme": {{ "name": "brand", "mode": "light" }},
                "viewport": {{ "preset": "desktop" }},
                "data": {{ "source": "inline", "value": {{ "rows": [ {{ "id": 1, "title": "One" }} ] }} }},
                "state": {{
                    "form.email": {{ "type": "string", "default": "" }},
                    "ui.open": {{ "type": "bool", "default": false }}
                }},
                "root": {root_json}
            }} }}"#
        );
        Document::from_json(&source).unwrap()
    }

    #[test]
    fn alias_refs_resolve_in_the_enclosing_repeat_scope() {
        // Alias ref on the repeat node itself and in its subtree.
        let doc = scoped_frame(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "list", "type": "container",
                      "repeat": { "over": "@data.rows", "as": "row", "key": "id" },
                      "bindings": { "style.background": "@row.bg" },
                      "children": [
                          { "id": "t", "type": "text", "props": { "text": { "content": "@row.title" } } }
                      ] }
               ] }"#,
        );
        validate(&doc).unwrap_or_else(|e| panic!("{e:#?}"));

        // Outside the scope the same ref is an error.
        let errors = validate(&scoped_frame(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "t", "type": "text", "props": { "text": { "content": "@row.title" } } }
               ] }"#,
        ))
        .unwrap_err();
        assert_message(&errors, "matches no enclosing repeat/options alias");
    }

    #[test]
    fn nested_repeat_over_references_the_outer_alias() {
        // catalog.json pattern: `over: "@g.links"` inside the `g` repeat.
        let doc = scoped_frame(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "outer", "type": "container",
                      "repeat": { "over": "@data.rows", "as": "g", "key": "id" },
                      "children": [
                          { "id": "inner", "type": "container",
                            "repeat": { "over": "@g.links", "as": "l", "key": "target" },
                            "children": [
                                { "id": "t", "type": "text", "props": { "text": { "content": "@l.label" } } }
                            ] }
                      ] }
               ] }"#,
        );
        validate(&doc).unwrap_or_else(|e| panic!("{e:#?}"));
    }

    #[test]
    fn alias_shadows_a_state_var_with_the_same_first_segment() {
        // `form` is both a declared state prefix and a repeat alias: inside
        // the repeat the alias wins, outside the state path wins.
        let source = r#"{ "Frame": {
            "schema_version": "1.0.0",
            "id": "probe",
            "theme": { "name": "brand", "mode": "light" },
            "viewport": { "preset": "desktop" },
            "data": { "source": "inline", "value": { "rows": [] } },
            "state": { "form.email": { "type": "string", "default": "" } },
            "root": { "id": "root", "type": "page", "children": [
                { "id": "list", "type": "container",
                  "repeat": { "over": "@data.rows", "as": "form", "key": "id" },
                  "children": [
                      { "id": "t", "type": "text", "props": { "text": { "content": "@form.email" } } }
                  ] },
                { "id": "s", "type": "text", "props": { "text": { "content": "@form.email" } } }
            ] }
        } }"#;
        let doc = Document::from_json(source).unwrap();
        // Inside the repeat `@form.email` is an alias ref (item field);
        // outside it is the declared state path. Both validate.
        validate(&doc).unwrap_or_else(|e| panic!("{e:#?}"));
    }

    #[test]
    fn state_refs_must_match_declared_state_paths() {
        let doc = scoped_frame(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "e", "type": "text_input", "bindings": { "value": "@form.email" },
                      "a11y": { "label": "Email" } },
                    { "id": "v", "type": "container", "visible": "@ui.open" }
               ] }"#,
        );
        validate(&doc).unwrap_or_else(|e| panic!("{e:#?}"));

        let errors = validate(&scoped_frame(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "e", "type": "text_input", "bindings": { "value": "@form.emial" },
                      "a11y": { "label": "Email" } }
               ] }"#,
        ))
        .unwrap_err();
        assert_message(&errors, "is not a declared state path");
    }

    // -- `visible` must be boolean (maintainer decision, Wave 8 review) ----

    #[test]
    fn visible_state_ref_must_be_a_bool_state_var() {
        // `ui.open` is a declared bool state var: valid.
        let doc = scoped_frame(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "v", "type": "container", "visible": "@ui.open" }
               ] }"#,
        );
        validate(&doc).unwrap_or_else(|e| panic!("{e:#?}"));

        // `form.email` is a declared `string` state var: a TypeMismatch
        // Error-severity finding at the node path, and `validate` fails.
        let errors = validate(&scoped_frame(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "v", "type": "container", "visible": "@form.email" }
               ] }"#,
        ))
        .unwrap_err();
        let finding = errors
            .iter()
            .find(|e| e.kind == IrErrorKind::TypeMismatch)
            .expect("a TypeMismatch finding");
        assert_eq!(finding.severity, Severity::Error);
        assert_eq!(finding.path, vec!["root", "v"]);
        assert_message(&errors, "must reference a `bool` state var");

        // The bool restriction does NOT apply to other ref positions: a
        // string state ref in a style binding position stays valid.
        let doc = scoped_frame(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "c", "type": "container",
                      "bindings": { "style.background": "@form.email" } }
               ] }"#,
        );
        validate(&doc).unwrap_or_else(|e| panic!("{e:#?}"));
    }

    #[test]
    fn visible_props_hole_must_be_declared_bool() {
        // A `bool`-typed props_schema prop: valid.
        let doc = Document::from_json(
            r#"{ "ComponentRegistry": { "components": { "flag_box": {
                "props_schema": { "flag": "bool" },
                "root": { "id": "self", "type": "container", "visible": "@props.flag" }
            } } } }"#,
        )
        .unwrap();
        validate(&doc).unwrap_or_else(|e| panic!("{e:#?}"));

        // A `string`-typed prop: TypeMismatch Error at the root path.
        let errors = validate(
            &Document::from_json(
                r#"{ "ComponentRegistry": { "components": { "label_box": {
                    "props_schema": { "label": "string" },
                    "root": { "id": "self", "type": "container", "visible": "@props.label" }
                } } } }"#,
            )
            .unwrap(),
        )
        .unwrap_err();
        let finding = errors
            .iter()
            .find(|e| e.kind == IrErrorKind::TypeMismatch)
            .expect("a TypeMismatch finding");
        assert_eq!(finding.severity, Severity::Error);
        assert_eq!(finding.path, vec!["components", "label_box", "self"]);
        assert_message(&errors, "must be declared as `bool` in props_schema");

        // An enum-typed prop is not bool either.
        let errors = validate(
            &Document::from_json(
                r#"{ "ComponentRegistry": { "components": { "tone_box": {
                    "props_schema": { "tone": "enum(a, b)" },
                    "root": { "id": "self", "type": "container", "visible": "@props.tone" }
                } } } }"#,
            )
            .unwrap(),
        )
        .unwrap_err();
        assert!(errors.iter().any(|e| e.kind == IrErrorKind::TypeMismatch));

        // An undeclared hole keeps the existing UndeclaredHole error and
        // gains no spurious type error.
        let errors = validate(
            &Document::from_json(
                r#"{ "ComponentRegistry": { "components": { "empty_box": {
                    "props_schema": {},
                    "root": { "id": "self", "type": "container", "visible": "@props.nope" }
                } } } }"#,
            )
            .unwrap(),
        )
        .unwrap_err();
        assert!(errors.iter().any(|e| e.kind == IrErrorKind::UndeclaredHole));
        assert!(!errors.iter().any(|e| e.kind == IrErrorKind::TypeMismatch));
    }

    #[test]
    fn visible_alias_ref_checks_statically_known_inline_data() {
        // scoped_frame's inline data: rows = [ { id: 1, title: "One" } ].
        // A repeat over @data.rows with a string field in `visible` is a
        // statically known non-boolean: TypeMismatch Error.
        let errors = validate(&scoped_frame(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "list", "type": "container",
                      "repeat": { "over": "@data.rows", "as": "row", "key": "id" },
                      "visible": "@row.title" }
               ] }"#,
        ))
        .unwrap_err();
        let finding = errors
            .iter()
            .find(|e| e.kind == IrErrorKind::TypeMismatch)
            .expect("a TypeMismatch finding");
        assert_eq!(finding.severity, Severity::Error);
        assert_message(&errors, "is not boolean in the inline data");

        // A bool field across all items: valid. Missing fields in some
        // items stay best-effort (skipped, not rejected).
        let source = r#"{ "Frame": {
            "schema_version": "1.0.0",
            "id": "probe",
            "theme": { "name": "brand", "mode": "light" },
            "viewport": { "preset": "desktop" },
            "data": { "source": "inline", "value": { "rows": [
                { "id": 1, "enabled": true }, { "id": 2, "enabled": false }, { "id": 3 }
            ] } },
            "root": { "id": "root", "type": "page", "children": [
                { "id": "list", "type": "container",
                  "repeat": { "over": "@data.rows", "as": "row", "key": "id" },
                  "visible": "@row.enabled" }
            ] }
        } }"#;
        let doc = Document::from_json(source).unwrap();
        validate(&doc).unwrap_or_else(|e| panic!("{e:#?}"));

        // One item with a present non-boolean field: rejected.
        let source = source.replace(r#"{ "id": 3 }"#, r#"{ "id": 3, "enabled": "yes" }"#);
        let doc = Document::from_json(&source).unwrap();
        let errors = validate(&doc).unwrap_err();
        assert!(errors.iter().any(|e| e.kind == IrErrorKind::TypeMismatch));

        // Best-effort boundary: mock data (type only known at runtime) is
        // never rejected by the static alias check.
        let mock = r#"{ "Frame": {
            "schema_version": "1.0.0",
            "id": "probe",
            "theme": { "name": "brand", "mode": "light" },
            "viewport": { "preset": "desktop" },
            "data": { "source": "mock", "fixtures": "fixtures/rows.json" },
            "root": { "id": "root", "type": "page", "children": [
                { "id": "list", "type": "container",
                  "repeat": { "over": "@data.rows", "as": "row", "key": "id" },
                  "visible": "@row.enabled" }
            ] }
        } }"#;
        let doc = Document::from_json(mock).unwrap();
        validate(&doc).unwrap_or_else(|e| panic!("{e:#?}"));

        // Best-effort boundary: an alias-chained `over` (`@g.links`) is not
        // statically resolvable here and is skipped, not rejected.
        let chained = scoped_frame(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "outer", "type": "container",
                      "repeat": { "over": "@data.rows", "as": "g", "key": "id" },
                      "children": [
                          { "id": "inner", "type": "container",
                            "repeat": { "over": "@g.links", "as": "l", "key": "target" },
                            "visible": "@l.enabled" }
                      ] }
               ] }"#,
        );
        validate(&chained).unwrap_or_else(|e| panic!("{e:#?}"));
    }

    #[test]
    fn visible_data_ref_checks_statically_known_inline_data() {
        // `@data.rows` resolves to a list in the inline data: statically
        // non-boolean -> TypeMismatch Error.
        let errors = validate(&scoped_frame(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "v", "type": "container", "visible": "@data.rows" }
               ] }"#,
        ))
        .unwrap_err();
        assert!(errors.iter().any(|e| e.kind == IrErrorKind::TypeMismatch));

        // A bool inline data value: valid.
        let source = r#"{ "Frame": {
            "schema_version": "1.0.0",
            "id": "probe",
            "theme": { "name": "brand", "mode": "light" },
            "viewport": { "preset": "desktop" },
            "data": { "source": "inline", "value": { "flag": true } },
            "root": { "id": "root", "type": "page", "children": [
                { "id": "v", "type": "container", "visible": "@data.flag" }
            ] }
        } }"#;
        let doc = Document::from_json(source).unwrap();
        validate(&doc).unwrap_or_else(|e| panic!("{e:#?}"));

        // Mock data: best-effort, never rejected statically.
        let mock = r#"{ "Frame": {
            "schema_version": "1.0.0",
            "id": "probe",
            "theme": { "name": "brand", "mode": "light" },
            "viewport": { "preset": "desktop" },
            "data": { "source": "mock", "fixtures": "fixtures/flag.json" },
            "root": { "id": "root", "type": "page", "children": [
                { "id": "v", "type": "container", "visible": "@data.flag" }
            ] }
        } }"#;
        let doc = Document::from_json(mock).unwrap();
        validate(&doc).unwrap_or_else(|e| panic!("{e:#?}"));
    }

    #[test]
    fn fn_visibility_shape_behavior_is_unchanged() {
        // `fn:` refs keep their shape-only check; the Rhai host signature
        // stays outside this pass.
        let doc = scoped_frame(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "v", "type": "container", "visible": "fn:has_error" }
               ] }"#,
        );
        validate(&doc).unwrap_or_else(|e| panic!("{e:#?}"));
    }

    #[test]
    fn data_refs_must_match_declared_data_names() {
        // Declared inline map key validates; unknown key errors; a frame
        // without data errors on any data ref.
        let doc = scoped_frame(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "list", "type": "container",
                      "repeat": { "over": "@data.rows", "as": "r", "key": "id" } }
               ] }"#,
        );
        validate(&doc).unwrap_or_else(|e| panic!("{e:#?}"));

        let errors = validate(&scoped_frame(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "list", "type": "container",
                      "repeat": { "over": "@data.rowz", "as": "r", "key": "id" } }
               ] }"#,
        ))
        .unwrap_err();
        assert_message(&errors, "`@data.rowz` is not a declared data name");

        let errors = validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "list", "type": "container",
                      "repeat": { "over": "@data.rows", "as": "r", "key": "id" } }
               ] }"#,
        ))
        .unwrap_err();
        assert_message(&errors, "the frame declares no `data`");
    }

    #[test]
    fn bare_data_ref_addresses_the_inline_root() {
        // settings.json pattern: inline data is the list itself.
        let source = r#"{ "Frame": {
            "schema_version": "1.0.0",
            "id": "probe",
            "theme": { "name": "brand", "mode": "light" },
            "viewport": { "preset": "desktop" },
            "data": { "source": "inline", "value": [ { "code": "br" } ] },
            "root": { "id": "root", "type": "page", "children": [
                { "id": "sel", "type": "select", "a11y": { "label": "Country" },
                  "options": { "over": "@data", "as": "c", "value": "@c.code", "label": "@c.code" } }
            ] }
        } }"#;
        let doc = Document::from_json(source).unwrap();
        validate(&doc).unwrap_or_else(|e| panic!("{e:#?}"));
    }

    #[test]
    fn props_holes_are_component_body_only() {
        // Outside a component body: error.
        let errors = validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "t", "type": "text", "props": { "text": { "content": "@props.label" } } }
               ] }"#,
        ))
        .unwrap_err();
        assert_message(&errors, "`@props.label` hole outside a component body");

        // Inside a body: declared validates, undeclared errors (covered by
        // undeclared_props_hole_in_a_body_is_an_error).
        let source = r#"{ "ComponentRegistry": {
            "schema_version": "1.0.0",
            "components": {
                "card": {
                    "props_schema": { "label": "string" },
                    "root": { "id": "self", "type": "container", "children": [
                        { "id": "t", "type": "text", "props": { "text": { "content": "@props.label" } } }
                    ] }
                }
            }
        } }"#;
        let doc = Document::from_json(source).unwrap();
        validate(&doc).unwrap_or_else(|e| panic!("{e:#?}"));
    }

    #[test]
    fn option_refs_are_option_template_only() {
        // Inside a template: valid.
        let doc = scoped_frame(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "sel", "type": "select", "a11y": { "label": "Pick" },
                      "options": { "over": "@data.rows", "as": "c", "value": "@c.id", "label": "@c.title",
                        "template": [
                            { "id": "row", "type": "text",
                              "props": { "text": { "content": "@option.label" } } }
                        ] } }
               ] }"#,
        );
        validate(&doc).unwrap_or_else(|e| panic!("{e:#?}"));

        // Outside a template: error.
        let errors = validate(&scoped_frame(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "t", "type": "text", "props": { "text": { "content": "@option.label" } } }
               ] }"#,
        ))
        .unwrap_err();
        assert_message(
            &errors,
            "`@option.*` ref `@option.label` is only valid inside a select option template",
        );
    }

    #[test]
    fn repeat_over_accepts_a_props_hole_inside_a_component_body() {
        // catalog.json `table` pattern: repeat over `@props.columns`.
        let source = r#"{ "ComponentRegistry": {
            "schema_version": "1.0.0",
            "components": {
                "table": {
                    "props_schema": { "columns": "list<{ label: string }>" },
                    "root": { "id": "self", "type": "container", "children": [
                        { "id": "col", "type": "text",
                          "props": { "text": { "content": "@c.label" } },
                          "repeat": { "over": "@props.columns", "as": "c", "key": "label" } }
                    ] }
                }
            }
        } }"#;
        let doc = Document::from_json(source).unwrap();
        validate(&doc).unwrap_or_else(|e| panic!("{e:#?}"));
    }

    #[test]
    fn registry_bodies_skip_state_and_data_checks() {
        // No frame context in a registry body: state/data refs resolve at
        // the using frame, like tokens — they are not errors here.
        let source = r#"{ "ComponentRegistry": {
            "schema_version": "1.0.0",
            "components": {
                "card": {
                    "props_schema": {},
                    "root": { "id": "self", "type": "container", "children": [
                        { "id": "t", "type": "text", "props": { "text": { "content": "@form.email" } } },
                        { "id": "l", "type": "container",
                          "repeat": { "over": "@data.rows", "as": "r", "key": "id" } }
                    ] }
                }
            }
        } }"#;
        let doc = Document::from_json(source).unwrap();
        validate(&doc).unwrap_or_else(|e| panic!("{e:#?}"));
    }

    // -- B3: event contracts ------------------------------------------------

    #[test]
    fn event_names_are_checked_against_the_primitive_contract() {
        // Unknown event name on a primitive.
        let errors = validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "b", "type": "button", "props": { "button": { "label": "Save" } },
                      "a11y": { "label": "Save" }, "events": { "on_click": "save_form" } }
               ] }"#,
        ))
        .unwrap_err();
        assert_message(&errors, "event `on_click` is not exposed by `button`");
        assert!(errors.iter().any(|e| e.kind == IrErrorKind::BadEventRef));

        // Every documented contract name validates, overlay included.
        validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "b", "type": "button", "props": { "button": { "label": "Save" } },
                      "a11y": { "label": "Save" }, "events": { "on_press": "save_form" } },
                    { "id": "i", "type": "text_input", "a11y": { "label": "Email" },
                      "events": { "on_change": "on_edit", "on_submit": "on_send" } },
                    { "id": "s", "type": "select", "a11y": { "label": "Pick" },
                      "events": { "on_select": "on_pick" } },
                    { "id": "c", "type": "checkbox", "props": { "checkbox": { "label": "News" } },
                      "a11y": { "label": "News" }, "events": { "on_change": "on_toggle" } },
                    { "id": "r", "type": "radio", "props": { "radio": { "group": "g", "value": "v" } },
                      "a11y": { "label": "R" }, "events": { "on_change": "on_pick" } },
                    { "id": "w", "type": "switch", "props": { "switch": { "label": "Notify" } },
                      "a11y": { "label": "Notify" }, "events": { "on_change": "on_toggle" } },
                    { "id": "l", "type": "slider", "a11y": { "label": "Volume" },
                      "events": { "on_change": "on_slide" } },
                    { "id": "o", "type": "overlay", "events": { "on_dismiss": "close" } }
               ] }"#,
        ))
        .unwrap_or_else(|e| panic!("{e:#?}"));

        // Structural primitives expose no events.
        let errors = validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "c", "type": "container", "events": { "on_press": "save_form" } }
               ] }"#,
        ))
        .unwrap_err();
        assert_message(&errors, "event `on_press` is not exposed by `container`");
    }

    #[test]
    fn instance_event_keys_must_be_declared_by_the_component() {
        let source = r#"{ "Frame": {
            "schema_version": "1.0.0",
            "id": "probe",
            "theme": { "name": "brand", "mode": "light" },
            "viewport": { "preset": "desktop" },
            "components": {
                "card": {
                    "props_schema": {},
                    "events": { "on_open": "No payload." },
                    "root": { "id": "self", "type": "container" }
                }
            },
            "root": { "id": "root", "type": "page", "children": [
                { "id": "ok", "type": "card", "events": { "on_open": "open_card" } },
                { "id": "bad", "type": "card", "events": { "on_close": "close_card" } }
            ] }
        } }"#;
        let doc = Document::from_json(source).unwrap();
        let errors = validate(&doc).unwrap_err();
        assert_eq!(errors.len(), 1, "{errors:#?}");
        assert_message(
            &errors,
            "event `on_close` is not declared in the `events` of component `card`",
        );
        assert_eq!(errors[0].kind, IrErrorKind::BadEventRef);
    }

    #[test]
    fn structural_primitives_accept_events_with_an_explicit_a11y_role() {
        // Escape hatch (Wave 3D2): docs/ir-primitives.md §1 — a hand-composed
        // control (structural primitive + event + explicit a11y.role) is
        // always possible.
        validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "card", "type": "container",
                      "events": { "on_press": "open_card" },
                      "a11y": { "label": "Open the card", "role": "button" } },
                    { "id": "label", "type": "text",
                      "props": { "text": { "content": "x" } },
                      "events": { "on_press": "select_label" },
                      "a11y": { "label": "Select", "role": "button" } }
               ] }"#,
        ))
        .unwrap_or_else(|e| panic!("{e:#?}"));

        // Without an explicit role the same event key stays BadEventRef.
        let errors = validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "card", "type": "container",
                      "events": { "on_press": "open_card" } }
               ] }"#,
        ))
        .unwrap_err();
        assert_message(&errors, "event `on_press` is not exposed by `container`");
        assert!(errors.iter().any(|e| e.kind == IrErrorKind::BadEventRef));

        // An empty/whitespace role does not unlock the hatch (and is itself
        // a finding).
        let errors = validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "card", "type": "container",
                      "events": { "on_press": "open_card" },
                      "a11y": { "label": "Open", "role": "  " } }
               ] }"#,
        ))
        .unwrap_err();
        assert_message(&errors, "event `on_press` is not exposed by `container`");
        assert_message(&errors, "`a11y.role` must not be empty when present");

        // Interactive primitives keep their contract tables unchanged: the
        // hatch never widens them, role or not.
        let errors = validate(&frame_with_root(
            r#"{ "id": "root", "type": "page", "children": [
                    { "id": "b", "type": "button", "props": { "button": { "label": "Save" } },
                      "a11y": { "label": "Save", "role": "button" },
                      "events": { "on_click": "save_form" } }
               ] }"#,
        ))
        .unwrap_err();
        assert_message(&errors, "event `on_click` is not exposed by `button`");
    }

    // -- B6: props_schema grammar + type-checking ---------------------------

    #[test]
    fn malformed_props_schema_is_a_load_error_and_atomic() {
        let source = r#"{ "ComponentRegistry": {
            "schema_version": "1.0.0",
            "components": {
                "good": { "props_schema": { "label": "string" },
                          "root": { "id": "self", "type": "container" } },
                "bad": { "props_schema": { "label": "strng" },
                         "root": { "id": "self", "type": "container" } }
            }
        } }"#;
        let doc = Document::from_json(source).unwrap();
        let mut project = ProjectComponents::new();
        let errors = project
            .add_document("components/mixed.json", &doc)
            .unwrap_err();
        assert_message(&errors, "malformed type expression `strng`");
        assert!(errors.iter().any(|e| e.kind == IrErrorKind::BadData));
        // All-or-nothing: the well-formed component of the same file is not
        // added either.
        assert!(project.is_empty(), "namespace must stay unchanged");
    }

    #[test]
    fn malformed_props_schema_in_a_frame_local_component_is_an_error() {
        let source = r#"{ "Frame": {
            "schema_version": "1.0.0",
            "id": "probe",
            "theme": { "name": "brand", "mode": "light" },
            "viewport": { "preset": "desktop" },
            "components": {
                "card": { "props_schema": { "label": "stringish" },
                          "root": { "id": "self", "type": "container" } }
            },
            "root": { "id": "root", "type": "page" }
        } }"#;
        let doc = Document::from_json(source).unwrap();
        let errors = validate(&doc).unwrap_err();
        assert_message(&errors, "malformed type expression `stringish`");
    }

    #[test]
    fn instance_props_are_type_checked_against_the_schema() {
        let source = |props: &str| {
            format!(
                r#"{{ "Frame": {{
                    "schema_version": "1.0.0",
                    "id": "probe",
                    "theme": {{ "name": "brand", "mode": "light" }},
                    "viewport": {{ "preset": "desktop" }},
                    "components": {{
                        "card": {{
                            "props_schema": {{
                                "label": "string",
                                "count": "number",
                                "flag": "bool",
                                "variant": "enum(primary, secondary)",
                                "columns": "list<{{ label: string }}>"
                            }},
                            "root": {{ "id": "self", "type": "container" }}
                        }}
                    }},
                    "root": {{ "id": "root", "type": "page", "children": [
                        {{ "id": "c", "type": "card", "props": {props} }}
                    ] }} }} }}"#
            )
        };
        // All kinds matching.
        let doc = Document::from_json(&source(
            r#"{ "label": "Hi", "count": 3, "flag": true, "variant": "primary",
                  "columns": [ { "label": "Name" } ] }"#,
        ))
        .unwrap();
        validate(&doc).unwrap_or_else(|e| panic!("{e:#?}"));

        // Ref-valued props skip the type check (resolved at runtime).
        let doc = Document::from_json(&source(r#"{ "label": "@form.title", "count": "@form.n" }"#))
            .unwrap();
        // `@form.title`/`@form.n` are undeclared state paths in this frame —
        // scope errors, not type errors.
        let findings = validate_in(&doc, &ValidationContext::default());
        assert!(
            !findings.iter().any(|e| e.kind == IrErrorKind::TypeMismatch),
            "{findings:#?}"
        );

        // Mismatches.
        let doc = Document::from_json(&source(r#"{ "label": 5 }"#)).unwrap();
        let errors = validate(&doc).unwrap_err();
        assert_message(
            &errors,
            "instance prop `label` of `card`: expected string, found an integer",
        );

        let doc = Document::from_json(&source(r#"{ "count": "three" }"#)).unwrap();
        let errors = validate(&doc).unwrap_err();
        assert_message(&errors, "instance prop `count` of `card`: expected number");

        let doc = Document::from_json(&source(r#"{ "flag": "yes" }"#)).unwrap();
        let errors = validate(&doc).unwrap_err();
        assert_message(&errors, "instance prop `flag` of `card`: expected bool");

        let doc = Document::from_json(&source(r#"{ "variant": "ghost" }"#)).unwrap();
        let errors = validate(&doc).unwrap_err();
        assert_message(
            &errors,
            "`ghost` is not one of the enum members (primary, secondary)",
        );

        let doc = Document::from_json(&source(r#"{ "columns": [ { "label": 1 } ] }"#)).unwrap();
        let errors = validate(&doc).unwrap_err();
        assert_message(&errors, "item 0: field `label`: expected string");

        let doc = Document::from_json(&source(r#"{ "columns": [ { "name": "Name" } ] }"#)).unwrap();
        let errors = validate(&doc).unwrap_err();
        assert_message(&errors, "missing field `label`");

        let doc = Document::from_json(&source(r#"{ "columns": "not-a-list" }"#)).unwrap();
        let errors = validate(&doc).unwrap_err();
        assert_message(&errors, "expected a list of records");
        assert!(errors.iter().any(|e| e.kind == IrErrorKind::TypeMismatch));
    }

    #[test]
    fn variation_props_are_type_checked_against_the_schema() {
        let source = r#"{ "ComponentRegistry": {
            "schema_version": "1.0.0",
            "components": {
                "card": {
                    "props_schema": { "label": "string", "variant": "enum(primary, secondary)" },
                    "variations": {
                        "ok": { "props": { "label": "Hi", "variant": "primary" } },
                        "bad": { "props": { "label": 5, "variant": "ghost" } }
                    },
                    "root": { "id": "self", "type": "container" }
                }
            }
        } }"#;
        let doc = Document::from_json(source).unwrap();
        let errors = validate(&doc).unwrap_err();
        assert_message(
            &errors,
            "variation prop `label` of `card`: expected string, found an integer",
        );
        assert_message(&errors, "`ghost` is not one of the enum members");
        assert!(
            !errors
                .iter()
                .any(|e| e.message.contains("variation prop `label`")
                    && e.path == ["components", "card", "variations", "ok"]),
            "{errors:#?}"
        );
    }

    // -- B5: workspace validation -------------------------------------------

    fn workspace_project() -> Project {
        Project {
            schema_version: SchemaVersion("1.0.0".into()),
            meta: crate::document::ProjectMeta {
                id: "app".into(),
                name: "App".into(),
                author: "a".into(),
                created: "c".into(),
                updated: "u".into(),
            },
            defaults: crate::document::ProjectDefaults {
                theme: "brand".into(),
                mode: "light".into(),
            },
            boards: vec!["boards/main.json".into()],
            frames: None,
            themes: None,
            components_dir: Some("components".into()),
            design_system: None,
            assets_root: Some("assets".into()),
        }
    }

    fn workspace_board(placement_frame: &str, parent_project: &str) -> Board {
        Board {
            schema_version: Some(SchemaVersion("1.0.0".into())),
            meta: crate::document::BoardMeta {
                id: "main".into(),
                title: None,
            },
            parent: crate::document::ParentRef {
                project: parent_project.into(),
            },
            layout: Some("absolute".into()),
            grid: None,
            frames: vec![crate::document::Placement {
                id: "p1".into(),
                frame: placement_frame.into(),
                position: crate::values::Position { x: 0, y: 0 },
                viewport: None,
                mode: None,
                state: None,
            }],
        }
    }

    fn workspace_frame(id: &str) -> Frame {
        Frame {
            schema_version: Some(SchemaVersion("1.0.0".into())),
            id: id.into(),
            title: None,
            theme: ThemeRef {
                name: "brand".into(),
                mode: "light".into(),
            },
            viewport: Viewport::Preset {
                preset: crate::values::ViewportPreset::Desktop,
            },
            data: None,
            state: BTreeMap::new(),
            classes: BTreeMap::new(),
            components: BTreeMap::new(),
            states: BTreeMap::new(),
            breakpoints: Vec::new(),
            root: Node {
                id: "root".into(),
                kind: "page".into(),
                props: Props::default(),
                class: Vec::new(),
                style: Style::default(),
                states: BTreeMap::new(),
                bindings: BTreeMap::new(),
                events: BTreeMap::new(),
                visible: None,
                repeat: None,
                options: None,
                a11y: None,
                children: Vec::new(),
            },
        }
    }

    #[test]
    fn workspace_cross_document_refs_are_checked() {
        let ws = Workspace {
            project: Some(workspace_project()),
            boards: vec![(
                "boards/main.json".into(),
                workspace_board("frames/missing.json", "other-project"),
            )],
            frames: vec![("frames/login.json".into(), workspace_frame("login"))],
            registries: Vec::new(),
            design_system: None,
            themes: Vec::new(),
        };
        let findings = validate_workspace(&ws);
        // Dangling placement.frame.
        assert_message(
            &findings,
            "placement `frame` ref `frames/missing.json` does not resolve",
        );
        // Bad parent.project.
        assert_message(&findings, "board `parent.project` is `other-project`");
        assert!(
            findings
                .iter()
                .filter(|e| e.kind == IrErrorKind::DanglingRef && e.severity == Severity::Error)
                .count()
                >= 2,
            "{findings:#?}"
        );

        // A consistent workspace validates clean.
        let ws = Workspace {
            project: Some(workspace_project()),
            boards: vec![(
                "boards/main.json".into(),
                workspace_board("frames/login.json", "app"),
            )],
            frames: vec![("frames/login.json".into(), workspace_frame("login"))],
            registries: Vec::new(),
            design_system: None,
            themes: Vec::new(),
        };
        let findings = validate_workspace(&ws);
        assert_valid(&findings);

        // A project.boards entry with no loaded board dangles.
        let mut project = workspace_project();
        project.boards.push("boards/ghost.json".into());
        let ws = Workspace {
            project: Some(project),
            boards: vec![(
                "boards/main.json".into(),
                workspace_board("frames/login.json", "app"),
            )],
            frames: vec![("frames/login.json".into(), workspace_frame("login"))],
            registries: Vec::new(),
            design_system: None,
            themes: Vec::new(),
        };
        let findings = validate_workspace(&ws);
        assert_message(
            &findings,
            "project lists board `boards/ghost.json`, which is not loaded",
        );
    }

    #[test]
    fn workspace_design_system_refs_are_checked() {
        let ds = |parent_project: &str, palette_theme: &str| DesignSystem {
            schema_version: Some(SchemaVersion("1.0.0".into())),
            meta: crate::document::DsMeta {
                id: "default".into(),
                title: None,
                description: None,
            },
            parent: crate::document::ParentRef {
                project: parent_project.into(),
            },
            theme: "brand".into(),
            palette: Some(crate::document::TokenSection {
                theme: palette_theme.into(),
                groups: vec!["color".into()],
            }),
            typography: None,
            assets: None,
            components: Vec::new(),
        };
        let themes = vec![Theme {
            schema_version: Some(SchemaVersion("1.0.0".into())),
            name: "brand".into(),
            mode: "light".into(),
            extends: None,
            description: None,
            groups: BTreeMap::new(),
        }];

        // Consistent: clean.
        let ws = Workspace {
            project: Some(workspace_project()),
            boards: Vec::new(),
            frames: Vec::new(),
            registries: Vec::new(),
            design_system: Some(ds("app", "brand")),
            themes: themes.clone(),
        };
        // The project lists boards/main.json but no board is loaded: that
        // dangling ref is expected here, so filter to the DS findings.
        let findings = validate_workspace(&ws);
        assert!(
            !findings
                .iter()
                .any(|e| e.path.first().map(|s| s.as_str()) == Some("design_system")),
            "{findings:#?}"
        );

        // Bad parent.project and an unloaded TokenSection.theme.
        let ws = Workspace {
            project: Some(workspace_project()),
            boards: Vec::new(),
            frames: Vec::new(),
            registries: Vec::new(),
            design_system: Some(ds("other", "nope")),
            themes,
        };
        let findings = validate_workspace(&ws);
        assert_message(&findings, "design-system `parent.project` is `other`");
        assert_message(
            &findings,
            "design-system palette section theme `nope` is not loaded",
        );
    }

    #[test]
    fn workspace_placement_state_and_mode_overrides_are_checked() {
        let mut frame = workspace_frame("login");
        frame.states.insert(
            "email-invalid".into(),
            crate::document::FrameState {
                state: BTreeMap::new(),
                overrides: BTreeMap::new(),
            },
        );
        let mut board = workspace_board("frames/login.json", "app");
        board.frames[0].state = Some("email-invalid".into());
        board.frames[0].mode = Some("amoled".into());
        let ws = Workspace {
            project: Some(workspace_project()),
            boards: vec![("boards/main.json".into(), board)],
            frames: vec![("frames/login.json".into(), frame)],
            registries: Vec::new(),
            design_system: None,
            // No themes loaded: the mode override check skips.
            themes: Vec::new(),
        };
        assert_valid(&validate_workspace(&ws));

        // Unknown state name errors.
        let mut board = workspace_board("frames/login.json", "app");
        board.frames[0].state = Some("nope".into());
        let ws = Workspace {
            project: Some(workspace_project()),
            boards: vec![("boards/main.json".into(), board)],
            frames: vec![("frames/login.json".into(), workspace_frame("login"))],
            registries: Vec::new(),
            design_system: None,
            themes: Vec::new(),
        };
        let findings = validate_workspace(&ws);
        assert_message(&findings, "placement state `nope` is not declared");

        // With themes loaded, an unknown mode override errors.
        let mut board = workspace_board("frames/login.json", "app");
        board.frames[0].mode = Some("amoled".into());
        let ws = Workspace {
            project: Some(workspace_project()),
            boards: vec![("boards/main.json".into(), board)],
            frames: vec![("frames/login.json".into(), workspace_frame("login"))],
            registries: Vec::new(),
            design_system: None,
            themes: vec![Theme {
                schema_version: Some(SchemaVersion("1.0.0".into())),
                name: "brand".into(),
                mode: "light".into(),
                extends: None,
                description: None,
                groups: BTreeMap::new(),
            }],
        };
        let findings = validate_workspace(&ws);
        assert_message(
            &findings,
            "placement mode override `amoled` has no loaded theme document (`brand`, `amoled`)",
        );
    }

    #[test]
    fn example_workspaces_without_themes_have_no_errors() {
        // Each flatten example loaded into a Workspace WITHOUT themes
        // (shape-check-only mode; the with-themes end-to-end tests live in
        // loader.rs). Documents are drawn from the shared fixture manifest,
        // lib.rs; workspace keys are relative to each project directory.
        for prefix in ["hello_tabs_proto", "component_catalog_proto"] {
            let mut ws = Workspace::default();
            for (path, kind) in crate::EXAMPLE_DOCUMENTS {
                let Some(key) = path.strip_prefix(&format!("{prefix}/")) else {
                    continue;
                };
                if *kind == "Theme" {
                    continue; // themes deliberately not loaded
                }
                match parse(path) {
                    Document::Project(project) => ws.project = Some(project),
                    Document::Board(board) => ws.boards.push((key.to_string(), board)),
                    Document::Frame(frame) => ws.frames.push((key.to_string(), *frame)),
                    Document::ComponentRegistry(registry) => {
                        ws.registries.push((key.to_string(), registry))
                    }
                    Document::DesignSystem(ds) => ws.design_system = Some(ds),
                    Document::Theme(_) => unreachable!("themes skipped above"),
                }
            }

            let findings = validate_workspace(&ws);
            let errors: Vec<_> = findings
                .iter()
                .filter(|e| e.severity == Severity::Error)
                .collect();
            assert!(
                errors.is_empty(),
                "{prefix}: expected no errors, got {errors:#?}"
            );
        }
    }

    // -- check_theme ---------------------------------------------------------

    fn theme_doc(groups_json: &str, extends: Option<&str>) -> Document {
        let extends_json = extends
            .map(|e| format!(", \"extends\": \"{e}\""))
            .unwrap_or_default();
        let source = format!(
            r#"{{ "Theme": {{
                "schema_version": "1.0.0",
                "name": "brand",
                "mode": "light"{extends_json},
                "groups": {groups_json}
            }} }}"#
        );
        Document::from_json(&source).unwrap()
    }

    #[test]
    fn theme_documents_validate_cleanly() {
        // The theme fixtures, drawn from the shared fixture manifest (lib.rs).
        for (path, kind) in crate::EXAMPLE_DOCUMENTS {
            if *kind != "Theme" {
                continue;
            }
            let doc = parse(path);
            assert_valid(&validate_in(&doc, &ValidationContext::default()));
        }
        // A minimal valid theme with every documented shape.
        let doc = theme_doc(
            r##"{
                "color": { "$type": "color", "tokens": {
                    "primary": { "$value": "#4f46e5" },
                    "accent": { "$value": "{color.primary}", "$type": "color" }
                } },
                "space": { "$type": "dimension", "tokens": { "1": { "$value": "4px" } } }
            }"##,
            None,
        );
        assert_valid(&validate_in(&doc, &ValidationContext::default()));
    }

    #[test]
    fn theme_structural_rules_are_enforced() {
        // Bad group name.
        let doc = theme_doc(
            r#"{ "bad group": { "tokens": { "x": { "$value": "1" } } } }"#,
            None,
        );
        let findings = validate_in(&doc, &ValidationContext::default());
        assert_message(&findings, "token group name `bad group` must be non-empty");

        // Bad token name.
        let doc = theme_doc(
            r#"{ "color": { "tokens": { "": { "$value": "1" } } } }"#,
            None,
        );
        let findings = validate_in(&doc, &ValidationContext::default());
        assert_message(&findings, "token name `` must be non-empty");

        // Unknown $type on group and leaf.
        let doc = theme_doc(
            r#"{ "color": { "$type": "paint", "tokens": {
                "x": { "$value": "1", "$type": "colour" }
            } } }"#,
            None,
        );
        let findings = validate_in(&doc, &ValidationContext::default());
        assert_message(&findings, "unknown `$type` `paint`");
        assert_message(&findings, "unknown `$type` `colour`");

        // Malformed alias-shaped $value strings.
        for value in [
            "{color.primary",
            "color.primary}",
            "{color}",
            "{color.a.b}",
            "{}",
        ] {
            let doc = theme_doc(
                &format!(r#"{{ "color": {{ "tokens": {{ "x": {{ "$value": "{value}" }} }} }} }}"#),
                None,
            );
            let findings = validate_in(&doc, &ValidationContext::default());
            assert_message(&findings, "malformed alias `$value`");
        }

        // Empty extends.
        let doc = theme_doc(r#"{ "color": { "tokens": {} } }"#, Some("  "));
        let findings = validate_in(&doc, &ValidationContext::default());
        assert_message(&findings, "`extends` must not be empty when present");

        // All findings are errors.
        let doc = theme_doc(
            r#"{ "bad group": { "$type": "paint", "tokens": { "": { "$value": "{color}" } } } }"#,
            Some(""),
        );
        let findings = validate_in(&doc, &ValidationContext::default());
        assert!(
            findings.iter().all(|e| e.severity == Severity::Error),
            "{findings:#?}"
        );
        assert!(findings.len() >= 4, "{findings:#?}");
    }
}
