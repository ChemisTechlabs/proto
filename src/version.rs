//! Versioned IR envelope and the migration chain (docs/ir-lifecycle.md §3).
//!
//! `schema_version` is semver: major = incompatible, minor = additive.
//! Stored documents keep the version they were written in; loading dispatches
//! on it through [`VersionedIr`] and runs a chain of pure migrations
//! `v1 -> v2 -> ... -> current`, each a registered step, originals never
//! rewritten in place. The migration target is
//! [`CURRENT_SCHEMA_VERSION`](crate::validate::CURRENT_SCHEMA_VERSION), which
//! lives next to the version gate that rejects unsupported majors.
//!
//! **Storage decision.** Files and the wire keep the externally-tagged
//! [`Document`](crate::Document) wrapper (`{"Frame": {...}}`) — the root kind
//! tag resolves the kind from the file alone. The SurrealDB ingest stores the
//! inner content with the kind encoded by the table/record id
//! (`frame:login`, `component:custom_button`, ...); a docs wave records this
//! formally. [`VersionedIr`] wraps the whole document, version tag outside.

use crate::document::Document;

/// A stored document tagged with the schema major it was written in.
///
/// One variant per supported major; the chain grows as majors ship. Today
/// only v1 exists, so the envelope is a single variant over the current
/// [`Document`].
#[derive(Debug, Clone, PartialEq)]
pub enum VersionedIr {
    /// Schema major 1 (the current [`crate::validate::CURRENT_SCHEMA_VERSION`]
    /// major).
    V1(Document),
}

impl VersionedIr {
    /// Run the migration chain to the current schema version.
    ///
    /// Today the chain is empty — v1 IS the current major — so this is the
    /// identity; each future major adds one pure step here (`V1 -> V2`, ...)
    /// with a golden test per migration (docs/ir-lifecycle.md §3).
    pub fn migrate_to_latest(self) -> Document {
        match self {
            VersionedIr::V1(document) => document,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::validate::CURRENT_SCHEMA_VERSION;

    /// Golden no-op: with v1 the current major, migration changes nothing.
    #[test]
    fn v1_migration_is_the_identity_today() {
        // The envelope targets the major CURRENT_SCHEMA_VERSION declares.
        let (major, _, _) = crate::values::SchemaVersion(CURRENT_SCHEMA_VERSION.to_string())
            .semver()
            .expect("CURRENT_SCHEMA_VERSION is semver");
        assert_eq!(major, 1, "the V1 variant must match the current major");

        let source = r#"{ "Frame": {
            "schema_version": "1.0.0",
            "id": "login",
            "theme": { "name": "brand", "mode": "light" },
            "viewport": { "preset": "desktop" },
            "root": { "id": "root", "type": "page" }
        } }"#;
        let document = Document::from_json(source).unwrap();
        let migrated = VersionedIr::V1(document.clone()).migrate_to_latest();
        assert_eq!(migrated, document);
        // And the migrated document still round-trips through the wire form.
        assert_eq!(
            Document::from_json(&migrated.to_json()).unwrap(),
            document
        );
    }
}
