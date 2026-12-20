-- Places: relation edge board -> frame carrying the placement data.
-- Order is NOT semantic (absolute canvas; position is the data), so placements
-- are a relation table, not an embedded array. The edge id stays generated;
-- `name` carries the IR placement short id. ENFORCED matches the IR rule:
-- an unresolved placement frame is a load error. Reverse lookup frame -> boards
-- is a graph traversal, not a scan: SELECT <-places<-board FROM frame:$id;
-- Reference: docs/ir-project.md §8.
-- Note: apply via SurrealKit (sync or the Rust library); the interactive SQL
-- shell is line-based and rejects multi-line statements.
DEFINE TABLE places SCHEMALESS TYPE RELATION FROM board TO frame ENFORCED
  CHANGEFEED 30d;

DEFINE FIELD name ON places TYPE string;
DEFINE FIELD position ON places TYPE object;
DEFINE FIELD viewport ON places TYPE option<object>;
DEFINE FIELD mode ON places TYPE option<string>;
DEFINE FIELD state ON places TYPE option<string>;

-- One placement name per board (in = the board endpoint of the edge).
DEFINE INDEX places_board_name_unique ON places FIELDS in, name UNIQUE;
