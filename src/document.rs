//! Whole documents: the root kind tag resolves the type from the file alone.
//!
//! Reference: docs/ir.md Formats (root kind tag), docs/ir-project.md §3/§4/§5/§7
//! (project, themes, board, design system), docs/ir.md §2 (frame envelope).

use crate::component::{Component, ComponentRegistry, Variation};
use crate::node::{Node, NodePatch, StateLayer};
use crate::primitives::Props;
use crate::style::Style;
use crate::theme::Theme;
use crate::values::{IrValue, Position, SchemaVersion, Viewport};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Every whole document: JSON is the only format, serde externally tagged
/// (`{"Project": {...}}`). The file root may also carry an optional
/// `$schema` editor/validator hint next to the kind tag — a tooling
/// convention, not model state: the manual `Deserialize` impl drops it
/// before the tag resolves, and serialization never emits it.
/// `serde_json::from_str::<Document>` resolves the kind from the tag alone.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub enum Document {
    /// Workspace entry point (`project.json`): metadata and references only.
    Project(Project),
    /// Absolute canvas holding placements of frames.
    Board(Board),
    /// The IR document itself: envelope + node tree. Boxed: the frame is by
    /// far the largest variant and `Document` moves around as a whole.
    Frame(Box<Frame>),
    /// Design system page: palette, typography, component entries.
    DesignSystem(DesignSystem),
    /// Typed theme document: one mode of a theme's tokens (DTCG subset).
    Theme(Theme),
    /// A registry file: version + map id -> component.
    ComponentRegistry(ComponentRegistry),
}

impl Document {
    /// Kind name as written in the root tag.
    pub fn kind(&self) -> &'static str {
        match self {
            Document::Project(_) => "Project",
            Document::Board(_) => "Board",
            Document::Frame(_) => "Frame",
            Document::DesignSystem(_) => "DesignSystem",
            Document::Theme(_) => "Theme",
            Document::ComponentRegistry(_) => "ComponentRegistry",
        }
    }

    /// Short id of the document, when the kind has a single one
    /// (a registry holds many components and a theme document is identified
    /// by name + mode, so they have none).
    pub fn id(&self) -> Option<&str> {
        match self {
            Document::Project(p) => Some(&p.meta.id),
            Document::Board(b) => Some(&b.meta.id),
            Document::Frame(f) => Some(&f.id),
            Document::DesignSystem(ds) => Some(&ds.meta.id),
            Document::Theme(_) | Document::ComponentRegistry(_) => None,
        }
    }
}

/// Derived mirror of [`Document`] for the manual [`Deserialize`] impl: the
/// root `$schema` hint is stripped before this externally tagged enum
/// resolves the kind tag, so serde's derived single-key root check sees
/// exactly the tag.
#[derive(Deserialize)]
enum TaggedDocument {
    Project(Project),
    Board(Board),
    Frame(Box<Frame>),
    DesignSystem(DesignSystem),
    Theme(Theme),
    ComponentRegistry(ComponentRegistry),
}

impl From<TaggedDocument> for Document {
    fn from(tagged: TaggedDocument) -> Self {
        match tagged {
            TaggedDocument::Project(p) => Document::Project(p),
            TaggedDocument::Board(b) => Document::Board(b),
            TaggedDocument::Frame(f) => Document::Frame(f),
            TaggedDocument::DesignSystem(ds) => Document::DesignSystem(ds),
            TaggedDocument::Theme(t) => Document::Theme(t),
            TaggedDocument::ComponentRegistry(r) => Document::ComponentRegistry(r),
        }
    }
}

impl<'de> Deserialize<'de> for Document {
    /// The file root is an object holding the optional `$schema` tooling
    /// hint next to exactly one root kind tag. The hint is dropped (it is
    /// not model state); any other extra root key still fails the derived
    /// single-key tag check.
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let mut root = serde_json::Map::<String, serde_json::Value>::deserialize(deserializer)?;
        if let Some(hint) = root.remove("$schema") {
            if !hint.is_string() {
                return Err(serde::de::Error::custom(
                    "the root `$schema` hint must be a string",
                ));
            }
        }
        TaggedDocument::deserialize(serde_json::Value::Object(root))
            .map(Document::from)
            .map_err(serde::de::Error::custom)
    }
}

// ---------------------------------------------------------------------------
// Project
// ---------------------------------------------------------------------------

/// `project.json`: the workspace entry point. References only — assets and
/// boards are files on disk, nothing is embedded inline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Project {
    /// IR dialect version. Centralized here: required on the project root,
    /// optional (inherited) on every other document.
    pub schema_version: SchemaVersion,
    /// Workspace metadata (id, name, author, timestamps).
    pub meta: ProjectMeta,
    /// Theme/mode defaults for frames and placements that don't override.
    /// No viewport: size lives exclusively on the frame.
    pub defaults: ProjectDefaults,
    /// Explicit board list; order = menu order; missing file = load error.
    /// The list is the board set: boards load exclusively from it.
    pub boards: Vec<String>,
    /// Explicit frame list (paths). Absent = the loader discovers frame
    /// documents by scanning the project directory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frames: Option<Vec<String>>,
    /// Explicit theme list (paths). Absent = the loader discovers theme
    /// documents by scanning the project directory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub themes: Option<Vec<String>>,
    /// Directory scanned at import for project components. Absent = no
    /// project component registry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub components_dir: Option<String>,
    /// Path to the design system document.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub design_system: Option<String>,
    /// Base dir for the asset registry. Absent = no assets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assets_root: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectMeta {
    /// Short, un-namespaced (`app`); the Surreal id `project:app` is derived.
    pub id: String,
    /// Display name of the project.
    pub name: String,
    /// Author handle or name.
    pub author: String,
    /// Creation date (`yyyy-mm-dd`).
    pub created: String,
    /// Last update date (`yyyy-mm-dd`).
    pub updated: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectDefaults {
    /// Theme name (`themes/<theme>.json`).
    pub theme: String,
    /// Mode name (`themes/<theme>.<mode>.json`).
    pub mode: String,
}

// ---------------------------------------------------------------------------
// Board
// ---------------------------------------------------------------------------

/// A board: absolute canvas (`layout: "absolute"`, the only value in v1).
/// Frames are referenced through placements, never copied; frame documents
/// carry no `parent` back-reference.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Board {
    /// IR dialect version; absent = inherits the project's `schema_version`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema_version: Option<SchemaVersion>,
    /// Board metadata (id, optional title).
    pub meta: BoardMeta,
    /// Typed parent reference.
    pub parent: ParentRef,
    /// Board canvas; defaults to `"absolute"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<String>,
    /// Snap grid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grid: Option<GridConfig>,
    /// Placements: the only frame references in the workspace.
    pub frames: Vec<Placement>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BoardMeta {
    /// Short, un-namespaced (`main`); the Surreal id `board:main` is derived.
    pub id: String,
    /// Optional display title of the board.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

/// Parent reference, typed by field: `parent: ( project: "app" )`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ParentRef {
    /// Id of the project this document belongs to (`"app"`).
    pub project: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GridConfig {
    /// Snap grid cell size (px).
    pub size: u32,
    /// Whether the grid is visible while editing.
    pub visible: bool,
}

/// One frame placement: re-render the SAME frame with orthogonal overrides
/// (viewport x mode x state compose freely per placement).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Placement {
    /// Short placement id, unique within the board (`"login-desktop"`).
    pub id: String,
    /// Path/id of the frame document.
    pub frame: String,
    /// `( x, y )` offset on the absolute canvas.
    pub position: Position,
    /// Override of the frame's viewport (selects, never declares).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub viewport: Option<Viewport>,
    /// Override of the frame's theme mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    /// Named frame state to preview.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
}

// ---------------------------------------------------------------------------
// Frame (the IR)
// ---------------------------------------------------------------------------

/// The frame document: envelope (metadata, theme, viewport, data, state,
/// classes, frame-local components, frame states, breakpoints) + `root` node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    /// IR dialect version; absent = inherits the project's `schema_version`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema_version: Option<SchemaVersion>,
    /// Short, un-namespaced (`login`); Surreal id `frame:login` is derived.
    pub id: String,
    /// Editor label / layers tree.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Theme name + mode; nodes store only token references.
    pub theme: ThemeRef,
    /// Render rectangle; required — only the frame has a real size.
    pub viewport: Viewport,
    /// Data source declaration (inline value, mock fixtures, or api).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<FrameData>,
    /// Typed initial state; bindings resolve against these paths.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub state: BTreeMap<String, StateVar>,
    /// Named paint bundles.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub classes: BTreeMap<String, ClassDef>,
    /// Frame-local component registry (resolution: local > project > primitives).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub components: BTreeMap<String, Component>,
    /// Named frame states — whole-document presentation scenarios.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub states: BTreeMap<String, FrameState>,
    /// Width ranges keyed to the effective viewport width.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub breakpoints: Vec<Breakpoint>,
    /// Top node; conventionally `type: "page"`.
    pub root: Node,
}

/// Theme reference: `theme: ( name: "brand", mode: "light" )`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ThemeRef {
    /// Theme name (`"brand"`); selects the theme document.
    pub name: String,
    /// Mode name (`"light"`); selects one mode document of the theme.
    pub mode: String,
}

/// Frame data: `source` names the kind, the rest of the fields depend on it
/// (`mock` + fixtures/schema, `inline` + value, `api` + endpoint).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FrameData {
    /// Data source kind: `"mock"`, `"inline"`, or `"api"`.
    pub source: String,
    /// Path to the mock fixtures file (`source: "mock"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fixtures: Option<String>,
    /// Path to the schema validating the fixtures (`source: "mock"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema: Option<String>,
    /// Embedded data (`source: "inline"`): a map of collections or a list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<IrValue>,
    /// Production endpoint (`source: "api"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
}

/// One typed state variable: `path: ( type: "string", default: "" )`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StateVar {
    /// Value type name (`"string"`, `"number"`, `"bool"`); serialized as `type`.
    #[serde(rename = "type")]
    pub kind: String,
    /// Initial value of the state variable.
    pub default: IrValue,
}

/// A named paint bundle; a class entry may carry `states` too.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClassDef {
    /// Base paint bundle of the class.
    pub style: Style,
    /// Interaction state layers, keyed by state name.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub states: BTreeMap<String, StateLayer>,
}

/// A named frame state: state values plus id-keyed node patches.
/// Not node interaction states — whole-document presentation scenarios.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FrameState {
    /// State variable values of this preset, keyed by state path.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub state: BTreeMap<String, IrValue>,
    /// Id-keyed node patches applied while this state is active.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub overrides: BTreeMap<String, NodePatch>,
}

/// A width range with id-keyed patches, applied by the canvas when the
/// frame's effective viewport width is under `max`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Breakpoint {
    /// Apply the overrides when the effective viewport width is below this (px).
    pub max: u32,
    /// Id-keyed node patches applied within this width range.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub overrides: BTreeMap<String, NodePatch>,
}

// ---------------------------------------------------------------------------
// Design system
// ---------------------------------------------------------------------------

/// The design system document: sections over the project's single theme.
/// Each component entry = description column (inherited/overridden from the
/// component) + live preview column.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DesignSystem {
    /// IR dialect version; absent = inherits the project's `schema_version`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema_version: Option<SchemaVersion>,
    /// Design system metadata (id, title, description).
    pub meta: DsMeta,
    /// Typed parent reference to the project.
    pub parent: ParentRef,
    /// The project's single theme; previews offer its modes.
    pub theme: String,
    /// Palette section: swatches from these token groups.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub palette: Option<TokenSection>,
    /// Fonts/typography section.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub typography: Option<TokenSection>,
    /// Asset ids (logos/icons) shown in the DS.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assets: Option<Vec<String>>,
    /// Component entries; order is page order.
    pub components: Vec<DsEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DsMeta {
    /// Short, un-namespaced (`default`); the Surreal record id is derived from it.
    pub id: String,
    /// Display title of the design system page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Short description of the design system.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// A token-group section: `( theme: "brand", groups: ["color"] )`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TokenSection {
    /// Theme name the token groups are read from.
    pub theme: String,
    /// Token group names rendered in this section (e.g. `["color"]`).
    pub groups: Vec<String>,
}

/// One design system entry. `title`/`description`/`variations` override or
/// extend what is inherited from the referenced component.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DsEntry {
    /// Component name from `components/` or a primitive name.
    #[serde(rename = "ref")]
    pub referenced: String,
    /// Display title; defaults to the component's `title`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Per-project usage override; defaults to the component's `description`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Per-project visibility override for this entry's listing; defaults to
    /// the component's `listed`. Visibility only — resolution unaffected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub listed: Option<bool>,
    /// Live preview config for this entry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<Preview>,
    /// Extra per-project demos on top of the component's official variations.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub variations: BTreeMap<String, Variation>,
}

/// Live preview config; per-entry layout (no global layout).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Preview {
    /// Modes the user can switch between; default = all modes of the theme.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modes: Option<Vec<String>>,
    /// Maximum preview canvas; the component sizes itself within it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub viewport: Option<PreviewViewport>,
    /// Container wrapping the component: where column-vs-grid is declared.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<PreviewFrame>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PreviewViewport {
    /// Maximum preview canvas width (px); the component sizes itself within it.
    pub max_width: u32,
    /// Maximum preview canvas height (px).
    pub max_height: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PreviewFrame {
    /// Container props wrapping the component in the preview.
    #[serde(default, skip_serializing_if = "Props::is_empty")]
    pub props: Props,
    /// Container style wrapping the component in the preview.
    #[serde(default, skip_serializing_if = "Style::is_empty")]
    pub style: Style,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::values::{Viewport, ViewportPreset};

    fn example(path: &str) -> String {
        std::fs::read_to_string(format!("{}/examples/{}", env!("CARGO_MANIFEST_DIR"), path))
            .unwrap()
    }

    const PROJECT_JSON: &str = r##"{"Project":{"schema_version":"1.0.0","meta":{"id":"app","name":"App","author":"gui","created":"2025-12-14","updated":"2025-12-14"},"defaults":{"theme":"brand","mode":"light"},"boards":["boards/main.json"],"components_dir":"components","design_system":"design_system.json","assets_root":"assets"}}"##;
    const BOARD_JSON: &str = r##"{"Board":{"schema_version":"1.0.0","meta":{"id":"main","title":"Main"},"parent":{"project":"app"},"layout":"absolute","grid":{"size":8,"visible":true},"frames":[{"id":"login-desktop","frame":"frames/login.json","position":{"x":0,"y":0}},{"id":"login-amoled-mobile","frame":"frames/login.json","position":{"x":1500,"y":0},"viewport":{"preset":"mobile"},"mode":"amoled"},{"id":"login-email-invalid","frame":"frames/login.json","position":{"x":0,"y":950},"state":"email-invalid"}]}}"##;
    const LOGIN_JSON: &str = r##"{"Frame":{"schema_version":"1.0.0","id":"login","title":"Login","theme":{"name":"brand","mode":"light"},"viewport":{"preset":"desktop"},"state":{"form.email":{"type":"string","default":""},"form.email_error":{"type":"string","default":""}},"classes":{"btn":{"style":{"background":"$color.primary","color":"$color.on-primary","radius":"$radius.md"}},"screen":{"style":{"background":"$color.surface"}}},"states":{"email-invalid":{"state":{"form.email_error":"invalid"},"overrides":{"email":{"style":{"border-color":"$color.error"}}}}},"root":{"id":"root","type":"page","props":{"page":{"gap":"$space.2","layout":"column","padding":"$space.4","scroll":"none"}},"class":["screen"],"children":[{"id":"title","type":"text","props":{"text":{"content":"Welcome back","size":"$text.lg"}},"style":{"color":"$color.on-surface"}},{"id":"email","type":"text_input","props":{"text_input":{"input_type":"email","placeholder":"Email"}},"bindings":{"value":"@form.email"},"events":{"on_change":"on_email_change"},"a11y":{"label":"Email","role":"textbox"}},{"id":"submit","type":"custom_button","props":{"label":"Sign in","margin":"$space.4","variant":"primary"},"events":{"on_press":"submit_form"}}]}}}"##;
    const SETTINGS_JSON: &str = r##"{"Frame":{"schema_version":"1.0.0","id":"settings","title":"Settings","theme":{"name":"brand","mode":"light"},"viewport":{"preset":"desktop"},"data":{"source":"inline","value":[{"code":"br","flag":"asset:flag-br","name":"Brazil"},{"code":"pt","flag":"asset:flag-pt","name":"Portugal"},{"code":"us","flag":"asset:flag-us","name":"United States"}]},"state":{"form.country":{"type":"string","default":"br"}},"root":{"id":"root","type":"page","props":{"page":{"gap":"$space.4","layout":"column","padding":"$space.4"}},"children":[{"id":"country","type":"select","props":{"select":{"placeholder":"Select country","width":{"mode":"fill"}}},"bindings":{"value":"@form.country"},"events":{"on_select":"on_country_select"},"options":{"over":"@data","as":"c","value":"@c.code","label":"@c.name","template":[{"id":"opt-row","type":"container","props":{"container":{"align":"center","gap":"$space.2","layout":"row","padding":"$space.2"}},"children":[{"id":"opt-flag","type":"image","props":{"image":{"fit":"cover","height":{"mode":"fixed","value":14},"src":"@c.flag","width":{"mode":"fixed","value":20}}}},{"id":"opt-label","type":"text","props":{"text":{"content":"@c.name"}},"style":{"typography":"$type.body"}}]}]},"a11y":{"label":"Country","role":"combobox"}}]}}}"##;
    const SIGNUP_JSON: &str = r##"{"Frame":{"schema_version":"1.0.0","id":"signup","title":"Sign up","theme":{"name":"brand","mode":"light"},"viewport":{"preset":"desktop"},"state":{"form.plan":{"type":"string","default":"free"}},"root":{"id":"root","type":"page","props":{"page":{"gap":"$space.4","layout":"column","padding":"$space.4"}},"children":[{"id":"plan-group","type":"container","props":{"container":{"gap":"$space.1","layout":"column"}},"a11y":{"label":"Choose your plan","role":"radiogroup"},"children":[{"id":"plan-title","type":"text","props":{"text":{"content":"Choose your plan"}},"style":{"typography":"$type.heading-3"}},{"id":"plan-free","type":"radio_option","props":{"group":"plan","label":"Free","value":"free"},"bindings":{"value":"@form.plan"},"events":{"on_change":"on_plan_change"}},{"id":"plan-pro","type":"radio_option","props":{"group":"plan","label":"Pro","value":"pro"},"bindings":{"value":"@form.plan"},"events":{"on_change":"on_plan_change"}},{"id":"plan-team","type":"radio_option","props":{"group":"plan","label":"Team","value":"team"},"bindings":{"value":"@form.plan"},"events":{"on_change":"on_plan_change"}}]}]}}}"##;
    const DS_JSON: &str = r##"{"DesignSystem":{"schema_version":"1.0.0","meta":{"id":"default","title":"Design System","description":"Core components of the App brand."},"parent":{"project":"app"},"theme":"brand","palette":{"theme":"brand","groups":["color"]},"typography":{"theme":"brand","groups":["type","font"]},"assets":["logo","logo-dark"],"components":[{"ref":"custom_button","preview":{"modes":["light","amoled"],"viewport":{"max_width":480,"max_height":320},"frame":{"props":{"container":{"align":"start","gap":"$space.3","layout":"column","padding":"$space.4"}},"style":{"background":"$color.canvas"}}}},{"ref":"chip","title":"Chip","description":"Compact label. Prefer a row/grid of chips for filters.","preview":{"frame":{"props":{"container":{"gap":"$space.2","layout":"row","padding":"$space.4"}}}},"variations":{"off":{"props":{"label":"Off"}},"on":{"props":{"label":"On"}}}}]}}"##;

    #[test]
    fn parses_project_document() {
        let doc: Document = Document::from_json(PROJECT_JSON).unwrap();
        let Document::Project(p) = doc else {
            panic!("expected Project");
        };
        assert_eq!(p.meta.id, "app");
        assert_eq!(p.defaults.theme, "brand");
        assert_eq!(p.defaults.mode, "light");
        assert_eq!(p.boards, vec!["boards/main.json"]);
        assert_eq!(p.components_dir.as_deref(), Some("components"));
        assert_eq!(p.design_system.as_deref(), Some("design_system.json"));
        assert_eq!(p.assets_root.as_deref(), Some("assets"));
    }

    #[test]
    fn parses_board_with_placement_overrides() {
        let doc: Document = Document::from_json(BOARD_JSON).unwrap();
        let Document::Board(b) = doc else {
            panic!("expected Board");
        };
        assert_eq!(b.meta.id, "main");
        assert_eq!(b.parent.project, "app");
        assert_eq!(b.layout.as_deref(), Some("absolute"));
        assert_eq!(b.grid.as_ref().unwrap().size, 8);
        assert_eq!(b.frames.len(), 3);
        // the three compose the axes viewport x mode x state over one frame
        let mobile = b
            .frames
            .iter()
            .find(|f| f.id == "login-amoled-mobile")
            .unwrap();
        assert_eq!(mobile.frame, "frames/login.json");
        assert_eq!(mobile.position, Position { x: 1500, y: 0 });
        assert_eq!(
            mobile.viewport,
            Some(Viewport::Preset {
                preset: ViewportPreset::Mobile
            })
        );
        assert_eq!(mobile.mode.as_deref(), Some("amoled"));
        let invalid = b
            .frames
            .iter()
            .find(|f| f.id == "login-email-invalid")
            .unwrap();
        assert_eq!(invalid.state.as_deref(), Some("email-invalid"));
        assert_eq!(invalid.viewport, None);
    }

    #[test]
    fn board_rejects_the_removed_background_key_at_parse_time() {
        // Regression: `Board` used to carry a `background` token ref. The
        // field is removed totally (the board canvas background is
        // editor-owned app chrome now), and `deny_unknown_fields` must
        // reject the old key at parse time instead of silently accepting
        // or ignoring it.
        let source = r##"{"Board":{"schema_version":"1.0.0","meta":{"id":"main"},"parent":{"project":"app"},"layout":"absolute","background":"$color.canvas","frames":[]}}"##;
        let err = Document::from_json(source).unwrap_err();
        let message = err.to_string();
        assert!(
            message.contains("background"),
            "expected the unknown-field error to name `background`, got: {message}"
        );
    }

    #[test]
    fn parses_frame_login() {
        let doc: Document = Document::from_json(LOGIN_JSON).unwrap();
        let Document::Frame(f) = doc else {
            panic!("expected Frame");
        };
        assert_eq!(f.id, "login");
        assert_eq!(f.theme.name, "brand");
        assert_eq!(f.theme.mode, "light");
        assert_eq!(
            f.viewport,
            Viewport::Preset {
                preset: ViewportPreset::Desktop
            }
        );
        assert_eq!(f.state.len(), 2);
        let email = f.state.get("form.email").unwrap();
        assert_eq!(email.kind, "string");
        // named frame states declared by the frame (selected by placements)
        let preset = f.states.get("email-invalid").unwrap();
        assert_eq!(
            preset.state.get("form.email_error"),
            Some(&IrValue::Str("invalid".into()))
        );
        assert_eq!(preset.overrides.len(), 1);
        assert!(f.classes.contains_key("btn"));
        assert_eq!(f.root.kind, "page");
        // instance of a component: subtree never repeated
        let submit = f.root.children.iter().find(|n| n.id == "submit").unwrap();
        assert_eq!(submit.kind, "custom_button");
    }

    #[test]
    fn parses_frame_settings_with_data_and_options() {
        let doc: Document = Document::from_json(SETTINGS_JSON).unwrap();
        let Document::Frame(f) = doc else {
            panic!("expected Frame");
        };
        assert_eq!(f.id, "settings");
        let data = f.data.as_ref().unwrap();
        assert_eq!(data.source, "inline");
        assert!(data.value.is_some());
        let country = f.root.children.iter().find(|n| n.id == "country").unwrap();
        assert!(country.options.is_some());
    }

    #[test]
    fn parses_frame_signup_with_component_instances() {
        let doc: Document = Document::from_json(SIGNUP_JSON).unwrap();
        let Document::Frame(f) = doc else {
            panic!("expected Frame");
        };
        assert_eq!(f.id, "signup");
        // three instances of the same component: same group, same bound path
        let radios: Vec<&Node> = f
            .root
            .children
            .iter()
            .flat_map(|c| c.children.iter())
            .filter(|n| n.kind == "radio_option")
            .collect();
        assert_eq!(radios.len(), 3);
        assert!(
            radios
                .iter()
                .all(|r| r.bindings.get("value") == Some(&"@form.plan".to_string()))
        );
    }

    #[test]
    fn parses_frame_catalog_with_local_components() {
        // The big de-para: data + classes + 7 frame-local components + repeats.
        let doc: Document =
            Document::from_json(&example("component_catalog_proto/catalog.frame.json")).unwrap();
        let Document::Frame(f) = doc else {
            panic!("expected Frame");
        };
        assert_eq!(f.id, "catalog");
        assert!(f.data.as_ref().unwrap().value.is_some());
        assert!(f.classes.len() > 50);
        assert_eq!(f.components.len(), 7);
        assert!(f.state.len() >= 18);
        // frame-local component without metadata: props_schema + root only
        let box_c = f.components.get("box").unwrap();
        assert_eq!(box_c.title, None);
        assert_eq!(box_c.root.kind, "container");
    }

    #[test]
    fn parses_structure_document_without_schema_version() {
        // Flatten structure files carry no schema_version; the version is
        // centralized at the project root.
        let doc = Document::from_json(
            r#"{ "Board": { "meta": { "id": "main" }, "parent": { "project": "app" }, "frames": [] } }"#,
        )
        .unwrap();
        let Document::Board(b) = doc else {
            panic!("expected Board");
        };
        assert_eq!(b.schema_version, None);
    }

    #[test]
    fn parses_root_schema_hint_and_rejects_it_inside_the_tag() {
        // The `$schema` hint lives at the file root, next to the kind tag;
        // it is tooling-only, not model state: accepted and dropped.
        let doc = Document::from_json(
            r#"{ "$schema": "../../schemas/ir.schema.json", "Theme": { "name": "brand", "mode": "light" } }"#,
        )
        .unwrap();
        let Document::Theme(t) = &doc else {
            panic!("expected Theme");
        };
        assert_eq!(t.schema_version, None);
        // Serialization never emits the hint.
        assert!(!doc.to_json().contains("$schema"));

        // A non-string hint is a parse error.
        assert!(
            Document::from_json(r#"{ "$schema": 42, "Theme": { "name": "b", "mode": "light" } }"#)
                .is_err()
        );

        // Inside the kind tag it is an unknown field (deny_unknown_fields).
        assert!(
            Document::from_json(
                r#"{ "Theme": { "$schema": "../../schemas/ir.schema.json", "name": "brand", "mode": "light" } }"#
            )
            .is_err()
        );
    }

    #[test]
    fn parses_design_system() {
        let doc: Document = Document::from_json(DS_JSON).unwrap();
        let Document::DesignSystem(ds) = doc else {
            panic!("expected DesignSystem");
        };
        assert_eq!(ds.meta.id, "default");
        assert_eq!(ds.parent.project, "app");
        assert_eq!(ds.theme, "brand");
        assert_eq!(ds.palette.as_ref().unwrap().groups, vec!["color"]);
        assert_eq!(ds.typography.as_ref().unwrap().groups, vec!["type", "font"]);
        assert_eq!(ds.assets, Some(vec!["logo".into(), "logo-dark".into()]));
        assert_eq!(ds.components.len(), 2);
        // entry with full preview
        let button = &ds.components[0];
        assert_eq!(button.referenced, "custom_button");
        let preview = button.preview.as_ref().unwrap();
        assert_eq!(preview.modes, Some(vec!["light".into(), "amoled".into()]));
        assert_eq!(
            preview.viewport,
            Some(PreviewViewport {
                max_width: 480,
                max_height: 320
            })
        );
        // entry with per-project overrides and extra variations
        let chip = &ds.components[1];
        assert_eq!(chip.title.as_deref(), Some("Chip"));
        assert_eq!(chip.variations.len(), 2);
        // no listed override in this fixture: entries inherit the def's flag
        assert_eq!(button.listed, None);
        assert_eq!(chip.listed, None);
    }

    #[test]
    fn ds_entry_listed_override_round_trips() {
        // Optional per-project override on the entry; absent = inherit.
        let source = r#"{
            "DesignSystem": {
                "meta": { "id": "default" },
                "parent": { "project": "app" },
                "theme": "brand",
                "components": [
                    { "ref": "chip", "listed": false },
                    { "ref": "custom_button" }
                ]
            }
        }"#;
        let doc: Document = serde_json::from_str(source).unwrap();
        let Document::DesignSystem(ds) = doc else {
            panic!("expected DesignSystem");
        };
        assert_eq!(ds.components[0].listed, Some(false));
        assert_eq!(ds.components[1].listed, None);
        // round-trip: the override is emitted, the absent one is not
        let json = serde_json::to_string(&ds).unwrap();
        assert!(json.contains("\"listed\":false"), "got: {json}");
        let back: DesignSystem = serde_json::from_str(&json).unwrap();
        assert_eq!(ds, back);
        assert!(!json.contains("\"listed\":true"), "got: {json}");
    }

    #[test]
    fn frame_rejects_unknown_field() {
        let err = serde_json::from_str::<Frame>(
            r#"{ "schema_version": "1.0.0", "id": "x", "unknown": true,
                 "theme": { "name": "brand", "mode": "light" },
                 "viewport": { "preset": "desktop" },
                 "root": { "id": "root", "type": "page" } }"#,
        );
        assert!(err.is_err());
    }

    #[test]
    fn frame_states_and_breakpoints_parse() {
        // Docs snippets (ir-lifecycle.md §1); login.json declares the
        // `email-invalid` preset of the same shape.
        let f: Frame = serde_json::from_str(
            r#"{ "schema_version": "1.0.0", "id": "x",
                 "theme": { "name": "brand", "mode": "light" },
                 "viewport": { "preset": "desktop" },
                 "states": {
                     "menu-open": { "state": { "ui.menu_open": true },
                                    "overrides": { "sidebar": { "props": { "open": true } } } }
                 },
                 "breakpoints": [
                     { "max": 600, "overrides": { "root": { "props": { "container": { "layout": "column" } } } } }
                 ],
                 "root": { "id": "root", "type": "page" } }"#,
        )
        .unwrap();
        let menu = f.states.get("menu-open").unwrap();
        assert_eq!(menu.state.get("ui.menu_open"), Some(&IrValue::Bool(true)));
        assert_eq!(menu.overrides.len(), 1);
        assert_eq!(f.breakpoints[0].max, 600);
    }
}
