//! Proto IR — typed structs for the intermediate representation.
//!
//! JSON is the only format (docs/ir.md Formats): documents, fixtures, the
//! storage/wire form in SurrealDB, and the generated schema are all JSON.
//! Every whole document opens with its root kind tag — an optional
//! `$schema` editor/validator hint may sit next to it at the file root —
//! so [`Document`] resolves the kind from the file alone
//! (`{"Frame": {...}}`, serde externally tagged).
//!
//! Every IR struct derives [`schemars::JsonSchema`]; [`schema::ir_schema_json`]
//! generates the single combined schema (one `$defs` entry per struct, so
//! each struct stays independently addressable) that `proto schema` exports to
//! `schemas/ir.schema.json`.
//!
//! Reference: docs/ir.md and the per-topic pages under docs/.

#[cfg(feature = "gui")]
pub mod canvas;
pub mod component;
pub mod document;
pub mod live_update;
pub mod loader;
#[cfg(feature = "mcp")]
pub mod mcp;
pub mod node;
pub mod primitives;
pub mod prop_schema;
pub mod schema;
pub mod storage;
pub mod style;
pub mod theme;
pub mod validate;
pub mod values;
pub mod version;

pub use component::{Component, ComponentRegistry, Variation};
pub use document::{
    Board, BoardMeta, Breakpoint, ClassDef, DesignSystem, Document, DsEntry, DsMeta, Frame,
    FrameData, FrameState, GridConfig, ParentRef, Placement, Preview, PreviewFrame,
    PreviewViewport, Project, ProjectDefaults, ProjectMeta, StateVar, ThemeRef, TokenSection,
};
pub use loader::{LoadError, load_project};
pub use node::{A11y, Node, NodePatch, NodeType, Repeat, SelectItem, SelectOptions, StateLayer};
pub use primitives::{PrimitiveProps, Props};
pub use storage::{DDL_VERSION, StorageError, Store};
pub use style::Style;
pub use theme::{Theme, ThemeSet, TokenError, TokenGroup, TokenLeaf};
pub use validate::{
    CURRENT_SCHEMA_VERSION, IrError, IrErrorKind, ProjectComponents, Severity, SourceId,
    ValidationContext, Workspace, validate, validate_in, validate_workspace,
};
pub use values::{
    EventRef, FnRef, IrValue, Position, Prop, RefScope, SchemaVersion, StateRef, TokenRef,
    Viewport, ViewportPreset, classify_ref,
};
pub use version::VersionedIr;

impl Document {
    /// Parse a JSON document (root kind tag resolves the variant; an
    /// optional root `$schema` hint is accepted and dropped — it is
    /// tooling-only, not model state).
    pub fn from_json(source: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(source)
    }

    /// Serialize to the JSON form.
    ///
    /// Caveat: a non-finite `IrValue::Float` (NaN, ±∞) serializes to `null` —
    /// JSON has no non-finite numbers — making the round-trip silently
    /// lossy. Validation treats such values as data bugs.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("JSON serialization is infallible for these structs")
    }

    /// Serialize to pretty JSON (human-readable).
    pub fn to_json_pretty(&self) -> String {
        serde_json::to_string_pretty(self)
            .expect("JSON serialization is infallible for these structs")
    }
}

/// The single fixture manifest (Wave 3D2 B13): every example IR document as
/// `(path, expected root kind)`, relative to `examples/`. Explicit, no
/// globbing — `examples/component_catalog_html/index.html` and other non-IR files
/// are not documents. Every test site that enumerates example files draws
/// from this list.
#[cfg(test)]
pub(crate) const EXAMPLE_DOCUMENTS: &[(&str, &str)] = &[
    ("hello_tabs_proto/project.json", "Project"),
    ("hello_tabs_proto/hello.board.json", "Board"),
    ("hello_tabs_proto/list.board.json", "Board"),
    ("hello_tabs_proto/hello.frame.json", "Frame"),
    ("hello_tabs_proto/list.frame.json", "Frame"),
    ("hello_tabs_proto/brand.theme.json", "Theme"),
    ("component_catalog_proto/project.json", "Project"),
    ("component_catalog_proto/catalog.board.json", "Board"),
    ("component_catalog_proto/catalog.frame.json", "Frame"),
    ("component_catalog_proto/catalog.theme.json", "Theme"),
    ("component_catalog_proto/catalog.dark.theme.json", "Theme"),
    ("layout_gallery_proto/project.json", "Project"),
    ("layout_gallery_proto/gallery.board.json", "Board"),
    ("layout_gallery_proto/gallery.frame.json", "Frame"),
    ("layout_gallery_proto/gallery.theme.json", "Theme"),
    ("image_gallery_proto/project.json", "Project"),
    ("image_gallery_proto/gallery.board.json", "Board"),
    ("image_gallery_proto/gallery.frame.json", "Frame"),
    ("image_gallery_proto/gallery.theme.json", "Theme"),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn example(path: &str) -> String {
        std::fs::read_to_string(format!("{}/examples/{}", env!("CARGO_MANIFEST_DIR"), path))
            .unwrap()
    }

    /// Every example file must parse and report its kind.
    #[test]
    fn all_examples_resolve_their_kind_from_the_tag() {
        for (path, kind) in EXAMPLE_DOCUMENTS {
            let doc = Document::from_json(&example(path)).unwrap_or_else(|e| panic!("{path}: {e}"));
            assert_eq!(doc.kind(), *kind, "{path}");
        }

        let doc =
            Document::from_json(&example("component_catalog_proto/catalog.frame.json")).unwrap();
        assert_eq!(doc.kind(), "Frame");
        assert_eq!(doc.id(), Some("catalog"));
    }

    /// JSON round-trip: parse -> serialize -> parse -> equal document.
    ///
    /// Finite values only: a non-finite `IrValue::Float` serializes to `null`
    /// (JSON has no non-finite numbers) and validation rejects such values as
    /// data bugs, so they are outside the lossless round-trip contract.
    #[test]
    fn json_round_trip_is_lossless_for_finite_values() {
        for (path, _) in EXAMPLE_DOCUMENTS {
            let first =
                Document::from_json(&example(path)).unwrap_or_else(|e| panic!("{path}: {e}"));
            let json_str = first.to_json();
            let second = Document::from_json(&json_str)
                .unwrap_or_else(|e| panic!("{path} round-trip: {e}\n---\n{json_str}"));
            assert_eq!(first, second, "{path} changed across round-trip");
        }
    }

    /// The root kind tag is externally tagged, matching the convention.
    #[test]
    fn documents_are_externally_tagged() {
        let doc = Document::from_json(&example("hello_tabs_proto/project.json")).unwrap();
        let json = doc.to_json();
        assert!(json.starts_with(r#"{"Project":"#), "got: {json}");
    }

    /// Every example fixture validates against the combined JSON Schema.
    #[test]
    fn all_examples_validate_against_the_combined_schema() {
        let schema_value: serde_json::Value =
            serde_json::from_str(&schema::ir_schema_json()).unwrap();
        let validator = jsonschema::validator_for(&schema_value).unwrap();
        for (path, _) in EXAMPLE_DOCUMENTS {
            let instance: serde_json::Value =
                serde_json::from_str(&example(path)).unwrap_or_else(|e| panic!("{path}: {e}"));
            validator
                .validate(&instance)
                .unwrap_or_else(|e| panic!("{path} violates the IR schema: {e}"));
        }
    }

    /// The committed `schemas/ir.schema.json` is exactly the generated schema
    /// (single combined schema, centrally maintained).
    #[test]
    fn committed_schema_matches_the_generated_one() {
        let committed = std::fs::read_to_string(format!(
            "{}/schemas/ir.schema.json",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap();
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&committed).unwrap(),
            serde_json::from_str::<serde_json::Value>(&schema::ir_schema_json()).unwrap(),
            "schemas/ir.schema.json is stale; regenerate with `proto schema schemas/ir.schema.json`"
        );
    }
}
