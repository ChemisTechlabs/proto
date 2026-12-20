-- Design system document. `name` = meta.id; `parent` mirrors the IR parent.
-- Entry `ref` stays a string: an unresolved ref is a warning, not an error.
-- Reference: docs/ir-project.md §7, §8.
-- Note: apply via SurrealKit (sync or the Rust library); the interactive SQL shell is line-based and rejects multi-line statements.
DEFINE TABLE design_system SCHEMALESS CHANGEFEED 30d;

DEFINE FIELD schema_version ON design_system TYPE option<string>;
DEFINE FIELD name ON design_system TYPE string;
DEFINE FIELD title ON design_system TYPE option<string>;
DEFINE FIELD description ON design_system TYPE option<string>;
DEFINE FIELD parent ON design_system TYPE record<project>
  ASSERT record::exists($value)
  REFERENCE ON DELETE CASCADE;
-- The project's single theme, by name; previews offer its modes.
DEFINE FIELD theme ON design_system TYPE string;
DEFINE FIELD palette ON design_system TYPE option<object>;
DEFINE FIELD typography ON design_system TYPE option<object>;
DEFINE FIELD assets ON design_system TYPE option<array<string>>;
DEFINE FIELD components ON design_system TYPE array<object> DEFAULT [];
-- Storage metadata only (listing/sorting): never exported — the IR design
-- system envelope carries no date fields. `updated` is written by the
-- application on every save. Validated on engine 4.1.2.
DEFINE FIELD created ON design_system TYPE option<datetime> DEFAULT time::now();
DEFINE FIELD updated ON design_system TYPE option<datetime>;

DEFINE INDEX design_system_parent_name_unique ON design_system FIELDS parent, name
  UNIQUE;
DEFINE INDEX design_system_created ON design_system FIELDS created;
DEFINE INDEX design_system_updated ON design_system FIELDS updated;
