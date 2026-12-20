-- User: placeholder for future remote collaboration between users.
-- No authentication yet (no DEFINE ACCESS, no credentials): the embedded
-- single-user topology runs locally. `name` is the handle and stays UNIQUE
-- because attribution fields (revision.author) and the file-format
-- project.meta.author string resolve to user records through it.
-- Reference: docs/ir-project.md §8.
-- Note: apply via SurrealKit (sync or the Rust library); the interactive SQL
-- shell is line-based and rejects multi-line statements.
DEFINE TABLE user SCHEMALESS;

DEFINE FIELD name ON user TYPE string;
DEFINE FIELD display_name ON user TYPE option<string>;
DEFINE FIELD created ON user TYPE datetime DEFAULT time::now();

DEFINE INDEX user_name_unique ON user FIELDS name UNIQUE;
