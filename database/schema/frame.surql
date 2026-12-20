-- Frame: the IR document. `name` = frame.id. Envelope fields are typed; the
-- body (root, viewport, data, state, classes, components, states,
-- breakpoints) stays flexible and is validated in Rust at ingest.
-- Reference: docs/ir-project.md §8, docs/ir.md §2.
-- Note: apply via SurrealKit (sync or the Rust library); the interactive SQL shell is line-based and rejects multi-line statements.
DEFINE TABLE frame SCHEMALESS CHANGEFEED 30d;

DEFINE FIELD schema_version ON frame TYPE option<string>;
DEFINE FIELD name ON frame TYPE string;
DEFINE FIELD title ON frame TYPE option<string>;
DEFINE FIELD project ON frame TYPE record<project>
  ASSERT record::exists($value)
  REFERENCE ON DELETE CASCADE;
-- Selects exactly one theme document (name + mode). Hardened link: must
-- exist on write, and a referenced theme cannot be deleted (REJECT, not
-- CASCADE: deleting a shared theme must not delete frames; not IGNORE: that
-- allows dangling links). Required, matching the IR frame envelope
-- (docs/ir.md section 2). Validated on engine 4.1.2. Note: on the raw
-- engine, re-applying a CHANGED field definition fails ("already exists")
-- and needs DEFINE FIELD OVERWRITE; SurrealKit sync re-applies changed
-- files by content hash — verify on the SurrealKit path before relying on
-- re-application.
DEFINE FIELD theme ON frame TYPE record<theme>
  ASSERT record::exists($value)
  REFERENCE ON DELETE REJECT;
DEFINE FIELD viewport ON frame TYPE object;
DEFINE FIELD data ON frame TYPE option<object>;
DEFINE FIELD state ON frame TYPE option<object>;
DEFINE FIELD classes ON frame TYPE option<object>;
DEFINE FIELD components ON frame TYPE option<object>;
DEFINE FIELD states ON frame TYPE option<object>;
DEFINE FIELD breakpoints ON frame TYPE option<array<object>>;
DEFINE FIELD root ON frame TYPE object;
-- Storage metadata only (listing/sorting): never exported — the IR frame
-- envelope carries no date fields. `updated` is written by the application
-- on every save. Validated on engine 4.1.2.
DEFINE FIELD created ON frame TYPE option<datetime> DEFAULT time::now();
DEFINE FIELD updated ON frame TYPE option<datetime>;

DEFINE INDEX frame_project_name_unique ON frame FIELDS project, name UNIQUE;
DEFINE INDEX frame_title ON frame FIELDS title;
DEFINE INDEX frame_created ON frame FIELDS created;
DEFINE INDEX frame_updated ON frame FIELDS updated;
