-- Theme: one mode of a theme's tokens (DTCG subset). Identified by
-- (name, mode); `extends` stays a theme name string (cascade in Rust).
-- Reference: docs/ir-project.md §4, §8.
-- Note: apply via SurrealKit (sync or the Rust library); the interactive SQL shell is line-based and rejects multi-line statements.
DEFINE TABLE theme SCHEMALESS CHANGEFEED 30d;

DEFINE FIELD schema_version ON theme TYPE option<string>;
DEFINE FIELD name ON theme TYPE string;
DEFINE FIELD mode ON theme TYPE string;
DEFINE FIELD project ON theme TYPE record<project>
  ASSERT record::exists($value)
  REFERENCE ON DELETE CASCADE;
DEFINE FIELD extends ON theme TYPE option<string>;
DEFINE FIELD description ON theme TYPE option<string>;
-- Token content (groups -> tokens -> leaves); validated in Rust at ingest.
DEFINE FIELD groups ON theme TYPE option<object>;
-- Storage metadata only (listing/sorting): never exported — the IR theme
-- envelope carries no date fields. `updated` is written by the application
-- on every save. Validated on engine 4.1.2.
DEFINE FIELD created ON theme TYPE option<datetime> DEFAULT time::now();
DEFINE FIELD updated ON theme TYPE option<datetime>;

DEFINE INDEX theme_project_name_mode_unique ON theme FIELDS project, name, mode
  UNIQUE;
DEFINE INDEX theme_created ON theme FIELDS created;
DEFINE INDEX theme_updated ON theme FIELDS updated;
