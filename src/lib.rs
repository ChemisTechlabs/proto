//! Proto IR — typed structs for the intermediate representation.
//!
//! Both formats deserialize into the same structs: RON (human-facing,
//! `.ron` files) and JSON (storage/wire form, the SurrealDB twin). Every whole
//! document opens with its root kind tag, so [`Document`] resolves the kind
//! from the file alone.
//!
//! Reference: docs/ir.md and the per-topic pages under docs/.

pub mod component;
pub mod document;
pub mod node;
pub mod primitives;
pub mod validate;
pub mod values;

pub use component::{Component, ComponentRegistry, Variation};
pub use document::{
    Board, BoardMeta, Breakpoint, ClassDef, DesignSystem, Document, DsEntry, DsMeta, Frame,
    FrameData, FrameState, GridConfig, ParentRef, Placement, Preview, PreviewFrame,
    PreviewViewport, Project, ProjectDefaults, ProjectMeta, StateVar, ThemeRef, TokenSection,
};
pub use node::{A11y, Node, NodePatch, NodeType, Repeat, SelectItem, SelectOptions, StateLayer};
pub use validate::{IrError, ProjectComponents, validate, validate_in};
pub use values::{EventRef, FnRef, IrValue, Position, SchemaVersion, StateRef, TokenRef, Viewport};

/// RON options matching the file-format conventions:
///
/// - `IMPLICIT_SOME`: optional fields take bare values (`title: "Main"`),
///   never `Some("Main")`;
/// - `UNWRAP_VARIANT_NEWTYPES`: the root kind tag is single parens
///   (`Project(schema_version: ...)`), not double.
pub fn ron_options() -> ron::options::Options {
    use ron::extensions::Extensions;
    ron::options::Options::default()
        .with_default_extension(Extensions::IMPLICIT_SOME)
        .with_default_extension(Extensions::UNWRAP_VARIANT_NEWTYPES)
}

/// Parse any RON value (document or nested struct) with the project options.
pub fn ron_parse<T: serde::de::DeserializeOwned>(
    source: &str,
) -> Result<T, ron::error::SpannedError> {
    ron_options().from_str(source)
}

impl Document {
    /// Parse a RON document (root kind tag resolves the variant).
    pub fn from_ron(source: &str) -> Result<Self, ron::error::SpannedError> {
        ron_parse(source)
    }

    /// Parse a JSON document (externally tagged: `{"Project": {...}}`).
    pub fn from_json(source: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(source)
    }

    /// Serialize to the RON form (project options: bare `Some`, single parens).
    pub fn to_ron(&self) -> String {
        ron_options()
            .to_string(self)
            .expect("RON serialization is infallible for these structs")
    }

    /// Serialize to the JSON storage twin.
    ///
    /// Caveat: a non-finite `IrValue::Float` (NaN, ±∞) serializes to `null` —
    /// JSON has no non-finite numbers — making the round-trip silently
    /// lossy. Validation treats such values as data bugs.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("JSON serialization is infallible for these structs")
    }

    /// Serialize to pretty JSON (storage twin, human-readable).
    pub fn to_json_pretty(&self) -> String {
        serde_json::to_string_pretty(self)
            .expect("JSON serialization is infallible for these structs")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example(path: &str) -> String {
        std::fs::read_to_string(format!("{}/examples/{}", env!("CARGO_MANIFEST_DIR"), path))
            .unwrap()
    }

    /// Every example file, RON and JSON, must parse and report its kind.
    #[test]
    fn all_examples_resolve_their_kind_from_the_tag() {
        let cases: [(&str, &str); 9] = [
            ("full-project/project.ron", "Project"),
            ("full-project/boards/main.ron", "Board"),
            ("full-project/design_system.ron", "DesignSystem"),
            ("full-project/frames/login.ron", "Frame"),
            ("full-project/frames/settings.ron", "Frame"),
            ("full-project/frames/signup.ron", "Frame"),
            (
                "full-project/components/custom_button.ron",
                "ComponentRegistry",
            ),
            (
                "full-project/components/radio_option.ron",
                "ComponentRegistry",
            ),
            ("component-catalog-ir/catalog.ron", "Frame"),
        ];
        for (path, kind) in cases {
            let doc = Document::from_ron(&example(path)).unwrap_or_else(|e| panic!("{path}: {e}"));
            assert_eq!(doc.kind(), kind, "{path}");
        }

        // And the JSON storage twin.
        let doc = Document::from_json(&example("component-catalog-ir/catalog.json")).unwrap();
        assert_eq!(doc.kind(), "Frame");
        assert_eq!(doc.id(), Some("catalog"));
    }

    /// RON round-trip: parse -> serialize -> parse -> equal document.
    #[test]
    fn ron_round_trip_is_lossless() {
        let paths = [
            "full-project/project.ron",
            "full-project/boards/main.ron",
            "full-project/design_system.ron",
            "full-project/frames/login.ron",
            "full-project/frames/settings.ron",
            "full-project/frames/signup.ron",
            "full-project/components/custom_button.ron",
            "full-project/components/radio_option.ron",
            "component-catalog-ir/catalog.ron",
        ];
        for path in paths {
            let first =
                Document::from_ron(&example(path)).unwrap_or_else(|e| panic!("{path}: {e}"));
            let ron_str = first.to_ron();
            let second = Document::from_ron(&ron_str)
                .unwrap_or_else(|e| panic!("{path} round-trip: {e}\n---\n{ron_str}"));
            assert_eq!(first, second, "{path} changed across round-trip");
        }
    }

    /// JSON round-trip: parse -> serialize -> parse -> equal document.
    #[test]
    fn json_round_trip_is_lossless() {
        let json = example("component-catalog-ir/catalog.json");
        let first = Document::from_json(&json).unwrap();
        let second = Document::from_json(&first.to_json()).unwrap();
        assert_eq!(first, second);
    }

    /// The RON source and its JSON twin carry the same typed document, and
    /// the pretty JSON form parses back to it (exercises `to_json_pretty`).
    #[test]
    fn catalog_ron_and_json_twin_are_the_same_document() {
        let ron_doc = Document::from_ron(&example("component-catalog-ir/catalog.ron")).unwrap();
        let json_doc = Document::from_json(&example("component-catalog-ir/catalog.json")).unwrap();
        assert_eq!(ron_doc, json_doc);
        assert_eq!(
            Document::from_json(&ron_doc.to_json_pretty()).unwrap(),
            ron_doc
        );
    }

    /// The JSON twin is externally tagged, matching the convention.
    #[test]
    fn json_twin_is_externally_tagged() {
        let doc = Document::from_ron(&example("full-project/project.ron")).unwrap();
        let json = doc.to_json();
        assert!(json.starts_with(r#"{"Project":"#), "got: {json}");
    }
}
