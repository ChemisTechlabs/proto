-- Asset: registry entry for an external, content-addressed byte file.
-- Bytes live in the app data dir at assets/sha256/<hash>.<ext>, NOT in
-- SurrealKV; identical bytes deduplicate on disk via the shared path, so
-- records are unique per (project, hash) while the file store is global.
-- `origin_path` is provenance only: never used for rendering or export.
-- Import policy: never transcode on import (original bytes kept — re-encoding
-- a lossy source loses quality); accept PNG, JPEG, WebP, AVIF, GIF, SVG;
-- rendering efficiency comes from gpui's decoded-image cache, not the storage
-- format. kind=svg also carries vector-drawing output referenced as SVG
-- assets (future work). The reference spelling (bare id vs asset:-prefixed)
-- is an open product decision — docs/ir-data-events.md section 4.
-- Reference: docs/ir-project.md section 8, docs/ir-data-events.md section 4.
-- Note: apply via SurrealKit (sync or the Rust library); the interactive SQL
-- shell is line-based and rejects multi-line statements.
DEFINE TABLE asset SCHEMALESS CHANGEFEED 30d;

DEFINE FIELD schema_version ON asset TYPE option<string>;
DEFINE FIELD name ON asset TYPE string;
DEFINE FIELD project ON asset TYPE record<project>
  ASSERT record::exists($value)
  REFERENCE ON DELETE CASCADE;
DEFINE FIELD kind ON asset TYPE string
  ASSERT $value IN ['bitmap', 'svg'];
-- sha256 hex of the file bytes; format asserted in Rust at ingest.
DEFINE FIELD hash ON asset TYPE string;
DEFINE FIELD mime ON asset TYPE option<string>;
DEFINE FIELD width ON asset TYPE option<int>;
DEFINE FIELD height ON asset TYPE option<int>;
DEFINE FIELD origin_path ON asset TYPE option<string>;
DEFINE FIELD created ON asset TYPE option<datetime> DEFAULT time::now();

DEFINE INDEX asset_project_name_unique ON asset FIELDS project, name UNIQUE;
DEFINE INDEX asset_project_hash_unique ON asset FIELDS project, hash UNIQUE;
