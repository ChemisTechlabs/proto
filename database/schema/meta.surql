-- Meta: store-level state. The record id IS the key — an explicit exception
-- to the rand()+name id scheme (docs/ir-project.md section 8):
--   meta:ddl_version        { val: "<ddl version>" }
--   meta:migration_<name>   { val: "<name>", applied_at: <datetime> }
-- Written by the startup sequence: DDL via SurrealKit embed_schema!, then
-- pending numbered Rust data migrations in order, each recorded here. The
-- Rust migration runner is separate future work.
-- The field is `val`, not `value`: `value` collides with the VALUE keyword
-- and breaks SELECT projection (parse error, verified on engine 4.1.2).
-- Open points (docs/ir-project.md section 8): ddl_version source of truth
-- (code constant vs DDL hash); where DEFINE NAMESPACE/DATABASE live;
-- interaction of data migrations with the revision/rollback contract.
-- Note: apply via SurrealKit (sync or the Rust library); the interactive SQL
-- shell is line-based and rejects multi-line statements.
DEFINE TABLE meta SCHEMALESS;

DEFINE FIELD val ON meta TYPE option<string>;
DEFINE FIELD applied_at ON meta TYPE option<datetime> DEFAULT time::now();
