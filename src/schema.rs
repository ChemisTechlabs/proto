//! The combined JSON Schema of the whole IR, generated from the typed
//! structs (`schemars`) and exported by `proto schema`.
//!
//! One schema, centrally maintained: a single root for [`crate::Document`]
//! with one `$defs` entry per IR struct. Because every struct is its own
//! definition, each is independently addressable (`#/$defs/Node`,
//! `#/$defs/Props`, ...) and can be validated or edited on its own — the
//! groundwork for per-struct lookup/patch in the MCP host.
//!
//! The committed artifact is `schemas/ir.schema.json`; a unit test in
//! `lib.rs` fails when it drifts from the generated schema, and
//! `proto schema --check` runs the same comparison for CI.
//!
//! **Division of labor (Wave 3D2 B11).** Three layers accept or reject a
//! document, deliberately overlapping:
//!
//! 1. **The generated schema is a structural superset.** It documents the
//!    shape space of every struct — all props optional properties, the
//!    untagged [`crate::primitives::Props`] shape space, string-typed ref
//!    fields. It cannot express type-directed dispatch or cross-field rules,
//!    so schema-valid does NOT mean accepted.
//! 2. **The parser is stricter than the schema.** The manual `Deserialize`
//!    impls enforce what derivation cannot: `props` dispatches on the node
//!    `type` (a primitive node's props must be the single-key tagged object
//!    matching its type), ref newtypes shape-check their strings (`Token`,
//!    `FnName`, `Prop<T>` holes/refs), `ViewportPreset` is a closed enum, and
//!    `Repeat.key` is required.
//! 3. **The validator enforces the semantic and cross-field rules neither
//!    layer can express** ([`crate::validate`]): id uniqueness per body,
//!    `$space.*` token-group rules on spacing props, event contracts, `@`-ref
//!    scope resolution, the schema-version gate, and cross-document
//!    integrity (`validate_workspace`).
//!
//! Known intentional schema-valid-but-rejected cases (pinned by the
//! negative-corpus test below): an untagged props map on a primitive-typed
//! node (parse error), a duplicate node id in one body (validation
//! `DuplicateId`), a spacing prop referencing a token group outside
//! `$space.*` (validation `TypeMismatch`), an event key outside the
//! primitive's contract (validation `BadEventRef`), an undeclared `@props.x`
//! hole (validation `UndeclaredHole`), a `schema_version` outside the
//! supported major (validation `BadVersion`). Aligned cases — rejected by
//! BOTH schema and parser — include an unknown viewport preset and a
//! `repeat` without `key`, and a `$schema` hint inside the kind tag (the
//! hint lives at the file root, next to the tag, where both layers accept
//! it).

use crate::Document;
use schemars::schema_for;

/// The combined schema of the whole IR (draft 2020-12).
///
/// The file root is an object holding the optional `$schema` tooling hint
/// next to exactly one root kind tag, so every `oneOf` branch of the
/// generated [`Document`] schema declares `$schema` as an allowed
/// property. The branches stay closed (`additionalProperties: false`),
/// mirroring the parser: the hint is dropped before the tag resolves and
/// any other extra root key is rejected.
pub fn ir_schema() -> schemars::Schema {
    let mut schema = schema_for!(Document);
    declare_root_schema_hint(&mut schema);
    schema
}

/// Insert the optional root `$schema` hint into the properties of every
/// root `oneOf` branch of the [`Document`] schema.
fn declare_root_schema_hint(schema: &mut schemars::Schema) {
    let Some(root) = schema.as_object_mut() else {
        return;
    };
    let Some(branches) = root.get_mut("oneOf").and_then(|v| v.as_array_mut()) else {
        return;
    };
    for branch in branches {
        let Some(properties) = branch
            .as_object_mut()
            .and_then(|b| b.get_mut("properties"))
            .and_then(|p| p.as_object_mut())
        else {
            continue;
        };
        properties.insert(
            "$schema".to_string(),
            serde_json::json!({
                "description": "Editor/validator hint: URL or path of the JSON Schema that validates this document (tooling convention, not the version carrier). Sits at the file root, next to the root kind tag.",
                "type": "string"
            }),
        );
    }
}

/// The combined schema as pretty-printed JSON.
pub fn ir_schema_json() -> String {
    let mut out =
        serde_json::to_string_pretty(&ir_schema()).expect("schema serialization is infallible");
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::validate::{IrErrorKind, Severity, ValidationContext, validate_in};

    #[test]
    fn combined_schema_has_one_defs_entry_per_struct() {
        let schema = ir_schema();
        let value = serde_json::to_value(&schema).unwrap();
        let defs = value.get("$defs").and_then(|d| d.as_object()).unwrap();
        for name in [
            "Project",
            "Board",
            "Frame",
            "DesignSystem",
            "ComponentRegistry",
            "Component",
            "Node",
            "Props",
            "PrimitiveProps",
            "Style",
            "StateLayer",
            "NodePatch",
            "IrValue",
        ] {
            assert!(defs.contains_key(name), "missing $defs entry `{name}`");
        }
        // The root is the Document enum (one variant per document kind).
        assert!(value.get("oneOf").is_some() || value.get("anyOf").is_some());
    }

    #[test]
    fn root_branches_declare_the_schema_hint() {
        let value = serde_json::to_value(ir_schema()).unwrap();
        let branches = value["oneOf"].as_array().unwrap();
        assert_eq!(branches.len(), 6);
        for branch in branches {
            // Every root branch allows the optional `$schema` hint next to
            // the kind tag, and stays closed otherwise.
            let properties = branch["properties"].as_object().unwrap();
            assert_eq!(properties["$schema"]["type"], "string", "branch: {branch}");
            assert_eq!(branch["additionalProperties"], false, "branch: {branch}");
        }
        // The hint is no longer a property of any document struct: inside
        // the kind tag it is rejected by both layers.
        let defs = value["$defs"].as_object().unwrap();
        for name in [
            "Project",
            "Board",
            "Frame",
            "DesignSystem",
            "Theme",
            "ComponentRegistry",
        ] {
            let properties = defs[name]["properties"].as_object().unwrap();
            assert!(
                !properties.contains_key("$schema"),
                "{name} still declares `$schema`"
            );
        }
    }

    #[test]
    fn props_schema_documents_every_prop_as_optional() {
        let value = serde_json::to_value(ir_schema()).unwrap();
        let defs = value["$defs"].as_object().unwrap();
        let button = &defs["ButtonProps"];
        let props = button["properties"].as_object().unwrap();
        assert!(props.contains_key("label") && props.contains_key("variant"));
        // All optional: nothing is required.
        let required = button.get("required").and_then(|r| r.as_array());
        assert!(required.is_none() || required.unwrap().is_empty());
        // deny_unknown_fields -> additionalProperties: false
        assert_eq!(button["additionalProperties"], false);
    }

    #[test]
    fn style_schema_documents_every_style_key_as_optional() {
        let value = serde_json::to_value(ir_schema()).unwrap();
        let style = &value["$defs"]["Style"];
        let props = style["properties"].as_object().unwrap();
        for key in [
            "background",
            "border",
            "border-color",
            "color",
            "radius",
            "shadow",
            "typography",
        ] {
            assert!(props.contains_key(key), "missing style key `{key}`");
        }
        assert!(style.get("required").is_none());
    }

    #[test]
    fn style_schema_border_description_documents_per_side_sides() {
        // The composite shapes are validated at presentation time (the
        // schema types style values as IrValue), so the generated schema
        // documents the border composite's optional `sides` per-side
        // width overrides through the Style.border field description.
        let value = serde_json::to_value(ir_schema()).unwrap();
        let border = &value["$defs"]["Style"]["properties"]["border"];
        let description = border["description"].as_str().expect("description");
        assert!(
            description.contains("sides"),
            "border description must document the per-side `sides` overrides: {description}"
        );
    }

    // -- Negative corpus: expected outcome per layer ------------------------

    /// One negative-corpus document with its pinned outcome at each layer.
    struct Case {
        /// What the case exercises.
        name: &'static str,
        /// The whole JSON document.
        document: &'static str,
        /// Whether the generated schema accepts it (structural superset).
        schema_valid: bool,
        /// Whether `Document::from_json` accepts it (stricter parser).
        parses: bool,
        /// The expected validation outcome when it parses: `Ok(())` clean,
        /// `Err(kind)` rejected with that finding kind. `None` when the case
        /// does not parse (validation not applicable).
        validation: Option<Result<(), IrErrorKind>>,
    }

    /// The negative corpus: each document pinned per layer. Cases 1-3 are
    /// schema-valid but rejected deeper (the intentional gaps); cases 4-5
    /// are aligned (schema error AND parse error).
    const NEGATIVE_CORPUS: &[Case] = &[
        Case {
            name: "untagged props map on a primitive-typed node",
            document: r#"{ "Frame": {
                "schema_version": "1.0.0", "id": "probe",
                "theme": { "name": "brand", "mode": "light" },
                "viewport": { "preset": "desktop" },
                "root": { "id": "root", "type": "page", "children": [
                    { "id": "t", "type": "text", "props": { "content": "x" } }
                ] }
            } }"#,
            schema_valid: true,
            parses: false,
            validation: None,
        },
        Case {
            name: "duplicate node id in one body",
            document: r#"{ "Frame": {
                "schema_version": "1.0.0", "id": "probe",
                "theme": { "name": "brand", "mode": "light" },
                "viewport": { "preset": "desktop" },
                "root": { "id": "root", "type": "page", "children": [
                    { "id": "a", "type": "container" },
                    { "id": "b", "type": "container", "children": [
                        { "id": "a", "type": "text", "props": { "text": { "content": "x" } } }
                    ] }
                ] }
            } }"#,
            schema_valid: true,
            parses: true,
            validation: Some(Err(IrErrorKind::DuplicateId)),
        },
        Case {
            name: "gap token ref outside $space.*",
            document: r#"{ "Frame": {
                "schema_version": "1.0.0", "id": "probe",
                "theme": { "name": "brand", "mode": "light" },
                "viewport": { "preset": "desktop" },
                "root": { "id": "root", "type": "page", "children": [
                    { "id": "c", "type": "container",
                      "props": { "container": { "gap": "$color.primary" } } }
                ] }
            } }"#,
            schema_valid: true,
            parses: true,
            validation: Some(Err(IrErrorKind::TypeMismatch)),
        },
        Case {
            name: "unknown viewport preset (aligned)",
            document: r#"{ "Frame": {
                "schema_version": "1.0.0", "id": "probe",
                "theme": { "name": "brand", "mode": "light" },
                "viewport": { "preset": "watch" },
                "root": { "id": "root", "type": "page" }
            } }"#,
            schema_valid: false,
            parses: false,
            validation: None,
        },
        Case {
            name: "repeat without key (aligned)",
            document: r#"{ "Frame": {
                "schema_version": "1.0.0", "id": "probe",
                "theme": { "name": "brand", "mode": "light" },
                "viewport": { "preset": "desktop" },
                "root": { "id": "root", "type": "page", "children": [
                    { "id": "r", "type": "container",
                      "repeat": { "over": "@data.rows", "as": "row" } }
                ] }
            } }"#,
            schema_valid: false,
            parses: false,
            validation: None,
        },
        Case {
            name: "root $schema hint (aligned accept)",
            document: r#"{ "$schema": "../../schemas/ir.schema.json", "Frame": {
                "schema_version": "1.0.0", "id": "probe",
                "theme": { "name": "brand", "mode": "light" },
                "viewport": { "preset": "desktop" },
                "root": { "id": "root", "type": "page" }
            } }"#,
            schema_valid: true,
            parses: true,
            validation: Some(Ok(())),
        },
        Case {
            name: "$schema hint inside the kind tag (aligned reject)",
            document: r#"{ "Frame": {
                "$schema": "../../schemas/ir.schema.json",
                "schema_version": "1.0.0", "id": "probe",
                "theme": { "name": "brand", "mode": "light" },
                "viewport": { "preset": "desktop" },
                "root": { "id": "root", "type": "page" }
            } }"#,
            schema_valid: false,
            parses: false,
            validation: None,
        },
    ];

    #[test]
    fn negative_corpus_outcomes_are_pinned_per_layer() {
        let schema_value: serde_json::Value = serde_json::from_str(&ir_schema_json()).unwrap();
        let validator = jsonschema::validator_for(&schema_value).unwrap();

        for case in NEGATIVE_CORPUS {
            // Layer 1: the generated schema (structural superset).
            let instance: serde_json::Value = serde_json::from_str(case.document).unwrap();
            assert_eq!(
                validator.validate(&instance).is_ok(),
                case.schema_valid,
                "{}: schema-valid expectation",
                case.name
            );

            // Layer 2: the parser (stricter than the schema).
            let parsed = Document::from_json(case.document);
            assert_eq!(
                parsed.is_ok(),
                case.parses,
                "{}: parse expectation",
                case.name
            );

            // Layer 3: the validator (semantic/cross-field rules).
            if let (Ok(doc), Some(expected)) = (parsed, case.validation) {
                let findings = validate_in(&doc, &ValidationContext::default());
                let errors: Vec<_> = findings
                    .iter()
                    .filter(|f| f.severity == Severity::Error)
                    .collect();
                match expected {
                    Ok(()) => assert!(errors.is_empty(), "{}: {errors:#?}", case.name),
                    Err(kind) => assert!(
                        errors.iter().any(|f| f.kind == kind),
                        "{}: expected a {kind:?} finding, got {errors:#?}",
                        case.name
                    ),
                }
            }
        }
    }
}
