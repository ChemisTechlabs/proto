-- Revision: full-document snapshots for durable history. Originals are never
-- rewritten in place: each save appends a revision and updates the head
-- document. Complements the per-table CHANGEFEEDs (retention-bounded),
-- including across IR dialect major migrations.
-- The document kind is NOT stored: it is encoded in the `doc` record id and
-- derivable at query time via record::tb(doc).
-- Reference: docs/ir-project.md §8; docs/ir-lifecycle.md §3.
-- Note: apply via SurrealKit (sync or the Rust library); the interactive SQL
-- shell is line-based and rejects multi-line statements.
DEFINE TABLE revision SCHEMALESS;

-- Polymorphic link to the head document (any document table).
DEFINE FIELD doc ON revision TYPE record;
-- Attribution placeholder for future remote collaboration: optional plain
-- link (no cascade — deleting a user must not delete history).
DEFINE FIELD author ON revision TYPE option<record<user>>;
-- Monotonic per document.
DEFINE FIELD version ON revision TYPE int;
-- The full inner document content at this version.
DEFINE FIELD snapshot ON revision TYPE object;
DEFINE FIELD schema_version ON revision TYPE option<string>;
DEFINE FIELD created ON revision TYPE datetime DEFAULT time::now();

DEFINE INDEX revision_doc_version_unique ON revision FIELDS doc, version UNIQUE;
