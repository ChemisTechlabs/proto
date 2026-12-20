-- Board: absolute canvas holding placements of frames.
-- `name` = board.meta.id; `parent` mirrors the IR parent: (project: ...).
-- Placements live in the `places` relation table (board -> frame edges
-- carrying position and overrides); see database/schema/places.surql.
-- Reference: docs/ir-project.md §8.
-- Note: apply via SurrealKit (sync or the Rust library); the interactive SQL
-- shell is line-based and rejects multi-line statements.
DEFINE TABLE board SCHEMALESS CHANGEFEED 30d;

DEFINE FIELD schema_version ON board TYPE option<string>;
DEFINE FIELD name ON board TYPE string;
DEFINE FIELD title ON board TYPE option<string>;
DEFINE FIELD parent ON board TYPE record<project>
  ASSERT record::exists($value)
  REFERENCE ON DELETE CASCADE;
DEFINE FIELD layout ON board TYPE option<string>;
DEFINE FIELD grid ON board TYPE option<object>;
-- Storage metadata only (listing/sorting): never exported — the IR board
-- envelope carries no date fields. `updated` is written by the application
-- on every save. Validated on engine 4.1.2.
DEFINE FIELD created ON board TYPE option<datetime> DEFAULT time::now();
DEFINE FIELD updated ON board TYPE option<datetime>;

DEFINE INDEX board_parent_name_unique ON board FIELDS parent, name UNIQUE;
DEFINE INDEX board_created ON board FIELDS created;
DEFINE INDEX board_updated ON board FIELDS updated;
