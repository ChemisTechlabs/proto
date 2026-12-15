# IR lifecycle — frame states, validation, versioning

Back to [ir.md](ir.md).

## 1. Frame states, viewports, breakpoints

A frame declares named **state presets** — patches over the base document,
keyed by stable node id; subtrees are never copied. Board placements select a
state by name. Not to be confused with node interaction states
([ir-styles.md](ir-styles.md)): frame states are whole-document presentation
scenarios.

```ron
states: {
    "default":       ( state: {}, overrides: {} ),
    "menu-open":     ( state: { "ui.menu_open": true },
                       overrides: { "sidebar": ( props: { "open": true } ) } ),
    "email-invalid": ( state: { "form.email_error": "invalid" },
                       overrides: { "email": ( style: { "border-color": "$color.error" } ) } ),
}
```

- **Viewport** lives on the **frame** (`viewport: ( preset: "desktop" )` or
  `( width, height )`); presets: desktop 1440×900, laptop 1280×800,
  tablet 834×1112, mobile 390×844. The frame is the only level with a real
  size: the board canvas is absolute and has no viewport, and the project
  carries no viewport in `defaults` ([ir-project.md](ir-project.md) §2).
  A board placement's `viewport?` is a per-instance **override** — calling the
  same frame several times in one board, each at its own size (desktop /
  mobile / …) — never a new declaration; combined with `mode?`/`state?` it
  composes the variant axes ([ir-project.md](ir-project.md) §5).
- **Breakpoints**: not media queries, not states — width ranges keyed to the
  frame's **effective** viewport width (the placement's `viewport?` override
  when present, else the frame's own `viewport`), with id-keyed overrides,
  applied by the canvas:
  `breakpoints: [ ( max: 600, overrides: { "root": ( props: { "layout": "column" } ) } ) ]`.
- Measurements: DTCG `dimension` tokens; node sizing uses `fixed`/`fill`/`hug`,
  not CSS `width: 100%`.

## 2. Validation pipeline (all at load; whole document accept/reject)

1. Parse RON/JSON into `enum Document` via the root kind tag ([ir.md](ir.md)
   Formats), then into the versioned typed structs (`deny_unknown_fields`) —
   syntax/schema errors.
2. Resolve `type`: closed primitive enum or registered component (local >
   project) — unknown type = error; a component id equal to a primitive name
   is a load error.
3. Validate `props` against the type's prop struct: unknown prop, wrong value kind, missing required = error.
4. Component checks: every `@props.x` in a body declared in `props_schema`; instance props within schema; variation props within schema.
5. Event names exist in the Rhai host registry; signature matches the primitive's payload contract.
6. Token refs (`$...`) resolve; broken ref = error.
7. `states` only on interactive primitives, state names valid for the type.
8. a11y: `label` present on interactive primitives; leaves reject `children`.

A partially valid IR never renders.

**Implemented by the `proto` crate** (`src/validate.rs`, `validate` /
`validate_in`): steps 2, 3, 4, 7 and 8, plus the structural shape checks
documented there (binding targets, `repeat`/`visible`/`options` reference
shapes, `events` values, viewport presets, semver `schema_version`) — over both
formats, reading the same typed structs the parser produces. Steps **5** (event
names against the Rhai host registry, payload signatures) and **6** (token refs
resolve against the theme; only the `$...` prefix is checked today) are not
implemented yet, and neither is the migration chain of §3 or the SurrealDB
ingest (task #3).
Node id uniqueness — the "unique in the document" column of
[ir.md](ir.md) §3 — is not enforced by this pass.

## 3. Versioning and migration (task #1)

`schema_version` is semver: major = incompatible, minor = additive optional
fields. Stored documents keep their version; loading runs a chain of pure
migrations `v1 → v2 → ... → current`, each a registered `fn migrate(IrV1) -> IrV2`;
originals stay in SurrealDB history, never rewritten in place. Rust:
`enum VersionedIr { V1(IrV1), ... }` + `migrate_to_latest()`. Inline tests:
serde round-trip + a golden test per migration.

## 4. Open points

- Animation details: keyframes, multi-property, state-transition triggers (task #18).
- Asset storage: binary blobs in SurrealDB vs referenced local files.
- Rich text inside `text` (markup prop vs component composition).
- Bundle format for interchange/export: zip vs custom binary ([ir-project.md](ir-project.md) §1).
- Export fidelity tests between canvas and emitted code.
