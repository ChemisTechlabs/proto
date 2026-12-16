//! Whole documents: the root kind tag resolves the type from the file alone.
//!
//! Reference: docs/ir.md Formats (root kind tag), docs/ir-project.md §3/§5/§7
//! (project, board, design system), docs/ir.md §2 (frame envelope).

use crate::component::{Component, ComponentRegistry, Variation};
use crate::node::{Node, NodePatch, StateLayer};
use crate::values::{IrValue, Position, SchemaVersion, Viewport};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Every whole document, in both formats: RON writes the struct name before
/// the parentheses (`Project(...)`); JSON is the serde externally-tagged twin
/// (`{"Project": {...}}`). `ron::from_str::<Document>` and
/// `serde_json::from_str::<Document>` both resolve the kind from the tag.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Document {
    /// Workspace entry point (`project.ron`): metadata and references only.
    Project(Project),
    /// Absolute canvas holding placements of frames.
    Board(Board),
    /// The IR document itself: envelope + node tree. Boxed: the frame is by
    /// far the largest variant and `Document` moves around as a whole.
    Frame(Box<Frame>),
    /// Design system page: palette, typography, component entries.
    DesignSystem(DesignSystem),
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
            Document::ComponentRegistry(_) => "ComponentRegistry",
        }
    }

    /// Short id of the document, when the kind has a single one
    /// (a registry holds many components, so it has none).
    pub fn id(&self) -> Option<&str> {
        match self {
            Document::Project(p) => Some(&p.meta.id),
            Document::Board(b) => Some(&b.meta.id),
            Document::Frame(f) => Some(&f.id),
            Document::DesignSystem(ds) => Some(&ds.meta.id),
            Document::ComponentRegistry(_) => None,
        }
    }
}

// ---------------------------------------------------------------------------
// Project
// ---------------------------------------------------------------------------

/// `project.ron`: the workspace entry point. References only — assets and
/// boards are files on disk, nothing is embedded inline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    pub schema_version: SchemaVersion,
    pub meta: ProjectMeta,
    /// Theme/mode defaults for frames and placements that don't override.
    /// No viewport: size lives exclusively on the frame.
    pub defaults: ProjectDefaults,
    /// Explicit board list; order = menu order; missing file = load error.
    pub boards: Vec<String>,
    /// Directory scanned at import for project components.
    pub components_dir: String,
    /// Path to the design system document.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub design_system: Option<String>,
    /// Base dir for the asset registry.
    pub assets_root: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectMeta {
    /// Short, un-namespaced (`app`); the Surreal id `project:app` is derived.
    pub id: String,
    pub name: String,
    pub author: String,
    pub created: String,
    pub updated: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Board {
    pub schema_version: SchemaVersion,
    pub meta: BoardMeta,
    /// Typed parent reference.
    pub parent: ParentRef,
    /// Board canvas; defaults to `"absolute"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<String>,
    /// Canvas background token ref.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    /// Snap grid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grid: Option<GridConfig>,
    /// Placements: the only frame references in the workspace.
    pub frames: Vec<Placement>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoardMeta {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

/// Parent reference, typed by field: `parent: ( project: "app" )`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParentRef {
    pub project: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GridConfig {
    pub size: u32,
    pub visible: bool,
}

/// One frame placement: re-render the SAME frame with orthogonal overrides
/// (viewport x mode x state compose freely per placement).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Placement {
    pub id: String,
    /// Path/id of the frame document.
    pub frame: String,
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
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    pub schema_version: SchemaVersion,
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
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThemeRef {
    pub name: String,
    pub mode: String,
}

/// Frame data: `source` names the kind, the rest of the fields depend on it
/// (`mock` + fixtures/schema, `inline` + value, `api` + endpoint).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrameData {
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fixtures: Option<String>,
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
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StateVar {
    #[serde(rename = "type")]
    pub kind: String,
    pub default: IrValue,
}

/// A named paint bundle; a class entry may carry `states` too.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClassDef {
    pub style: BTreeMap<String, IrValue>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub states: BTreeMap<String, StateLayer>,
}

/// A named frame state: state values plus id-keyed node patches.
/// Not node interaction states — whole-document presentation scenarios.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FrameState {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub state: BTreeMap<String, IrValue>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub overrides: BTreeMap<String, NodePatch>,
}

/// A width range with id-keyed patches, applied by the canvas when the
/// frame's effective viewport width is under `max`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Breakpoint {
    pub max: u32,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub overrides: BTreeMap<String, NodePatch>,
}

// ---------------------------------------------------------------------------
// Design system
// ---------------------------------------------------------------------------

/// The design system document: sections over the project's single theme.
/// Each component entry = description column (inherited/overridden from the
/// component) + live preview column.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DesignSystem {
    pub schema_version: SchemaVersion,
    pub meta: DsMeta,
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DsMeta {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// A token-group section: `( theme: "brand", groups: ["color"] )`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TokenSection {
    pub theme: String,
    pub groups: Vec<String>,
}

/// One design system entry. `title`/`description`/`variations` override or
/// extend what is inherited from the referenced component.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<Preview>,
    /// Extra per-project demos on top of the component's official variations.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub variations: BTreeMap<String, Variation>,
}

/// Live preview config; per-entry layout (no global layout).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreviewViewport {
    pub max_width: u32,
    pub max_height: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PreviewFrame {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub props: BTreeMap<String, IrValue>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub style: BTreeMap<String, IrValue>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::values::Viewport;

    fn example(path: &str) -> String {
        std::fs::read_to_string(format!("{}/examples/{}", env!("CARGO_MANIFEST_DIR"), path))
            .unwrap()
    }

    #[test]
    fn parses_project_document() {
        let doc: Document = crate::ron_parse(&example("full-project/project.ron")).unwrap();
        let Document::Project(p) = doc else {
            panic!("expected Project");
        };
        assert_eq!(p.meta.id, "app");
        assert_eq!(p.defaults.theme, "brand");
        assert_eq!(p.defaults.mode, "light");
        assert_eq!(p.boards, vec!["boards/main.ron"]);
        assert_eq!(p.components_dir, "components");
        assert_eq!(p.design_system.as_deref(), Some("design_system.ron"));
        assert_eq!(p.assets_root, "assets");
    }

    #[test]
    fn parses_board_with_placement_overrides() {
        let doc: Document = crate::ron_parse(&example("full-project/boards/main.ron")).unwrap();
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
        assert_eq!(mobile.frame, "frames/login.ron");
        assert_eq!(mobile.position, Position { x: 1500, y: 0 });
        assert_eq!(
            mobile.viewport,
            Some(Viewport::Preset {
                preset: "mobile".into()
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
    fn parses_frame_login() {
        let doc: Document = crate::ron_parse(&example("full-project/frames/login.ron")).unwrap();
        let Document::Frame(f) = doc else {
            panic!("expected Frame");
        };
        assert_eq!(f.id, "login");
        assert_eq!(f.theme.name, "brand");
        assert_eq!(f.theme.mode, "light");
        assert_eq!(
            f.viewport,
            Viewport::Preset {
                preset: "desktop".into()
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
        let doc: Document = crate::ron_parse(&example("full-project/frames/settings.ron")).unwrap();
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
        let doc: Document = crate::ron_parse(&example("full-project/frames/signup.ron")).unwrap();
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
        // The big de-para: data + classes + 8 frame-local components + repeats.
        let doc: Document = crate::ron_parse(&example("component-catalog-ir/catalog.ron")).unwrap();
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
    fn parses_design_system() {
        let doc: Document = crate::ron_parse(&example("full-project/design_system.ron")).unwrap();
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
    }

    #[test]
    fn frame_rejects_unknown_field() {
        let err = crate::ron_parse::<Frame>(
            r#"Frame( schema_version: "1.0.0", id: "x", unknown: true,
                    theme: ( name: "brand", mode: "light" ),
                    viewport: ( preset: "desktop" ),
                    root: ( id: "root", type: "page" ) )"#,
        );
        assert!(err.is_err());
    }

    #[test]
    fn frame_states_and_breakpoints_parse() {
        // Docs snippets (ir-lifecycle.md §1); login.ron declares the
        // `email-invalid` preset of the same shape.
        let f: Frame = crate::ron_parse(
            r#"Frame( schema_version: "1.0.0", id: "x",
                     theme: ( name: "brand", mode: "light" ),
                     viewport: ( preset: "desktop" ),
                     states: {
                         "menu-open": ( state: { "ui.menu_open": true },
                                         overrides: { "sidebar": ( props: { "open": true } ) } ),
                     },
                     breakpoints: [
                         ( max: 600, overrides: { "root": ( props: { "layout": "column" } ) } ),
                     ],
                     root: ( id: "root", type: "page" ) )"#,
        )
        .unwrap();
        let menu = f.states.get("menu-open").unwrap();
        assert_eq!(menu.state.get("ui.menu_open"), Some(&IrValue::Bool(true)));
        assert_eq!(menu.overrides.len(), 1);
        assert_eq!(f.breakpoints[0].max, 600);
    }
}
