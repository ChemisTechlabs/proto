-- Project: the workspace entry point. One record per project inside the
-- single database. Envelope flattened: the IR meta object maps to top-level
-- fields (name = meta.id, title = meta.name, author, created, updated);
-- export re-nests them into meta. Reference: docs/ir-project.md §8.
-- Note: apply via SurrealKit (sync or the Rust library); the interactive SQL
-- shell is line-based and rejects multi-line statements.
DEFINE TABLE project SCHEMALESS CHANGEFEED 30d;

DEFINE FIELD schema_version ON project TYPE string;
DEFINE FIELD name ON project TYPE string;
DEFINE FIELD title ON project TYPE string;
DEFINE FIELD author ON project TYPE string;
DEFINE FIELD created ON project TYPE string;
DEFINE FIELD updated ON project TYPE string;
-- defaults: ( theme, mode ) as name strings; resolution happens in Rust.
DEFINE FIELD defaults ON project TYPE object;
-- Ordered board links; order = menu order (semantic data).
DEFINE FIELD boards ON project TYPE array<record<board>> DEFAULT [];

DEFINE INDEX project_name_unique ON project FIELDS name UNIQUE;
-- created/updated stay TYPE string: they are IR meta data round-tripped
-- verbatim (flattened project.meta decision, docs/ir-project.md section 8);
-- yyyy-mm-dd strings sort lexicographically. Unlike the other document
-- tables, no storage datetime is added here.
DEFINE INDEX project_updated ON project FIELDS updated;
