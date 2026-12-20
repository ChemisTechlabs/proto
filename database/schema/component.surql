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
-- User-facing visibility only (components palette + design-system listings);
-- default true, opt-out hides. Resolution by name is unaffected. Frame-local
-- declarations carry the flag inside the embedded frame.components map;
-- design-system entries carry their optional override in the flexible
-- components array. Reference: docs/ir-components.md, docs/ir-project.md §7.
DEFINE FIELD listed ON component TYPE bool DEFAULT true;
-- Public API: prop name -> type expression; validated in Rust at ingest.
DEFINE FIELD props_schema ON component TYPE object;
DEFINE FIELD events ON component TYPE option<object>;
DEFINE FIELD variations ON component TYPE option<object>;
DEFINE FIELD root ON component TYPE object;
-- Storage metadata only (listing/sorting): never exported — the IR component
-- envelope carries no date fields. `updated` is written by the application
-- on every save. Validated on engine 4.1.2.
DEFINE FIELD created ON component TYPE option<datetime> DEFAULT time::now();
DEFINE FIELD updated ON component TYPE option<datetime>;

DEFINE INDEX component_name_unique ON component FIELDS name UNIQUE;
DEFINE INDEX component_created ON component FIELDS created;
DEFINE INDEX component_updated ON component FIELDS updated;
