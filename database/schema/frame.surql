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
-- Selects exactly one theme document (name + mode); plain link, resolution in Rust.
DEFINE FIELD theme ON frame TYPE record<theme>;
DEFINE FIELD viewport ON frame TYPE object;
DEFINE FIELD data ON frame TYPE option<object>;
DEFINE FIELD state ON frame TYPE option<object>;
DEFINE FIELD classes ON frame TYPE option<object>;
DEFINE FIELD components ON frame TYPE option<object>;
DEFINE FIELD states ON frame TYPE option<object>;
DEFINE FIELD breakpoints ON frame TYPE option<array<object>>;
DEFINE FIELD root ON frame TYPE object;

DEFINE INDEX frame_project_name_unique ON frame FIELDS project, name UNIQUE;
DEFINE INDEX frame_title ON frame FIELDS title;
