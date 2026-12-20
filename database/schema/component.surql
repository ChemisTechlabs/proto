-- Component: application-wide unique (UNIQUE name), owned by a project.
-- `name` = the registry map key. Referenced Svelte-style from nodes in
-- frames and from other components, passing parameters, never copied.
-- Reference: docs/ir-project.md §6, §8; docs/ir-components.md.
-- Note: apply via SurrealKit (sync or the Rust library); the interactive SQL shell is line-based and rejects multi-line statements.
DEFINE TABLE component SCHEMALESS CHANGEFEED 30d;

DEFINE FIELD schema_version ON component TYPE option<string>;
DEFINE FIELD name ON component TYPE string;
DEFINE FIELD project ON component TYPE record<project>
  ASSERT record::exists($value)
  REFERENCE ON DELETE CASCADE;
DEFINE FIELD title ON component TYPE option<string>;
DEFINE FIELD description ON component TYPE option<string>;
DEFINE FIELD usage ON component TYPE option<string>;
-- Public API: prop name -> type expression; validated in Rust at ingest.
DEFINE FIELD props_schema ON component TYPE object;
DEFINE FIELD events ON component TYPE option<object>;
DEFINE FIELD variations ON component TYPE option<object>;
DEFINE FIELD root ON component TYPE object;

DEFINE INDEX component_name_unique ON component FIELDS name UNIQUE;
