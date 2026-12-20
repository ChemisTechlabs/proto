# IR lifecycle — frame states, validation, versioning

Back to [ir.md](ir.md).

## 1. Frame states, viewports, breakpoints

A frame declares named **state presets** — patches over the base document, keyed
by stable node id; subtrees are never copied. Board placements select a state by
name. Not to be confused with node interaction states
([ir-styles.md](ir-styles.md)): frame states are whole-document presentation
scenarios.

```json
"states": {
  "default": { "state": {}, "overrides": {} },
  "menu-open": { "state": { "ui.menu_open": true },
                 "overrides": { "sidebar": { "props": { "open": true } } } },
  "email-invalid": { "state": { "form.email_error": "invalid" },
                     "overrides": { "email": { "style": { "border-color": "$color.error" } } } }
}
```

- **Viewport** lives on the **frame** (`viewport: ( preset: "desktop" )` or
  `( width, height )`); presets: desktop 1440×900, laptop 1280×800, tablet
  834×1112, mobile 390×844 — a closed, parse-enforced enum
  ([ir-project.md](ir-project.md) §2). The frame is the only level with a real
  size: the board canvas is absolute and has no viewport, and the project
  carries no viewport in `defaults` ([ir-project.md](ir-project.md) §2). A board
  placement's `viewport?` is a per-instance **override** — calling the same
  frame several times in one board, each at its own size (desktop / mobile / …)
  — never a new declaration; combined with `mode?`/`state?` it composes the
  variant axes ([ir-project.md](ir-project.md) §5).
- **Breakpoints**: not media queries, not states — width ranges keyed to the
  frame's **effective** viewport width (the placement's `viewport?` override
  when present, else the frame's own `viewport`), with id-keyed overrides,
  applied by the canvas:
  `"breakpoints": [ { "max": 600, "overrides": { "root": { "props": { "container": { "layout": "column" } } } } } ]`.
- Measurements: DTCG `dimension` tokens; node sizing uses `fixed`/`fill`/`hug`,
  not CSS `width: 100%`.

## 2. Validation pipeline (all at load; whole document accept/reject)

1. Parse JSON into `enum Document` via the root kind tag ([ir.md](ir.md)
   Formats), then into the versioned typed structs (`deny_unknown_fields`) —
   syntax/schema errors. Props of a primitive node parse into its tagged prop
   struct, so unknown props, wrong value kinds and missing required props are
   parse errors. JSON is the only format.
2. Resolve `type`: closed primitive enum or registered component (local >
   project) — unknown type = error; a component id equal to a primitive name is
   a load error.
3. Validate `props` against the type's prop struct: unknown prop, wrong value
   kind, missing required = error.
4. Component checks: every `@props.x`/`@events.x` hole in a body declared in
   `props_schema`/`events`; instance props within schema (or placement geometry
   of the root); instance event keys within the declaring component's `events`;
   variation props within schema and type-checked against the parsed
   `props_schema` expressions; `props_schema` type expressions parse.
5. Event names checked against the per-primitive payload contract table and, for
   component instances, against the declaring component's `events` — **partially
   implemented**: the Rhai host fn registry and payload-signature checking are
   out of scope. Structural primitives (`page`, `container`, `text`, `image`)
   accept event keys only with an explicit non-empty `a11y.role`
   ([ir-data-events.md](ir-data-events.md) §2).
6. Token refs (`$...`) resolve — **partially implemented**: wired for frame
   documents only, against the frame's `theme`, when themes are loaded via
   `ValidationContext`; other document kinds stay shape-check-only (their refs
   resolve at the using frame).
7. `states` only on interactive primitives, state names valid for the type.
8. a11y: `label` present on interactive primitives; leaves reject `children`.

Also enforced, as pure structure: node id uniqueness **per body**; id-keyed
references and patches (state-layer `nodes` keys, frame-state/breakpoint
`overrides` keys, class state-layer node keys, overlay `anchor`, stack
`position.anchor`) must point into the same body; the `@`-ref scoping rules
([ir-data-events.md](ir-data-events.md) §1); binding targets; `repeat`/
`visible`/`options` reference shapes; `options` only on `select`; state-var kind
vocabulary and defaults; **`visible` must be boolean** — a `bool` state var, a
`bool`-typed `props_schema` declaration, or a statically known boolean in inline
data (alias/`@data` refs into `mock`/`api` data and runtime-only sources stay
best-effort, see [ir-data-events.md](ir-data-events.md) §1); `data.source`
combinations; frame states set only declared state paths; radio-group binding
exclusivity; spacing props referencing `$space.*`; parent-context rules (grid
`columns`, stack `position`, `wrap` on row/column); semver `schema_version` plus
the major-version gate (§3); explicit viewport sizes non-zero (preset names are
parse-enforced).

A partially valid IR never renders.

**Implemented by the `proto` crate** (`src/validate.rs`): all of the above, over
the single JSON format, reading the same typed structs the parser produces.
`validate(document)` returns `Err(findings)` iff any Error-severity finding
exists (warnings alone yield `Ok(())`); `validate_in(document, ctx)` returns ALL
findings. The required context is `ValidationContext` — the project component
namespace plus an optional `ThemeSet` (`themes: None` = shape-check-only mode).
Findings are `IrError { path, kind, severity, message }`; severity is `Error`
(blocking) or `Warning` (non-blocking — e.g. unresolved design-system component
refs, [ir-project.md](ir-project.md) §7).

**Write-path contract**: validation is whole-document at load; patches
(`NodePatch` in node state layers, frame states, breakpoints, class state
layers) are validated against their target within the body scope — the target id
must exist in the same body, the props tag must match the target's type (a
primitive target takes its own tagged props, a component target a map within
`props_schema` or placement geometry of its root), and holes inside the patch
are checked against the enclosing component's declarations. Patch failures
surface as `IrError` findings like any other.

Deliberately out of scope: the Rhai host fn registry and payload signatures
(step 5 remainder); token resolution for non-frame documents (registries, design
systems, boards and projects carry no theme context of their own); non-finite
floats inside typed `Number` prop fields; parent-context checks on instance-map
placement props; SurrealDB ingest (task #3).

## 3. Versioning and migration (task #1)

`schema_version` is semver: major = incompatible, minor = additive optional
fields. The version gate is enforced at validation (`check_schema_version`,
`src/validate.rs`; `CURRENT_SCHEMA_VERSION = "1.0.0"`): a malformed version is
an error; a major **newer** than the supported major is rejected (unknown future
contract); a major **older** is rejected with "no migration path registered
yet"; minor/patch differences within the supported major are additive and
accepted. The version is **centralized at the project root** (`project.json`,
required); structure documents (Board, Frame, Theme, DesignSystem,
ComponentRegistry) may omit `schema_version` — absent means they inherit the
project's version, and a present value is gated by the same rules.

The migration skeleton exists (`src/version.rs`):
`enum VersionedIr { V1(Document), ... }` + `migrate_to_latest()`. Today the
chain is empty — v1 IS the current major — so migration is the identity; each
future major adds one pure registered step `v1 → v2 → ... → current`, with a
golden test per migration. Stored documents keep their version; originals stay
in SurrealDB history, never rewritten in place.

**Storage decision**: files and the wire keep the externally-tagged root wrapper
(`{"Frame": {...}}`); the database stores the inner content with the kind
encoded by the table name, with a generated record id and the short id in a
`name` field — see [ir-project.md](ir-project.md) §8.

## 4. Open points

- Animation details: keyframes, multi-property, state-transition triggers (task
  #18).
- Asset storage: **decided** — content-addressed files in the app data dir, not
  blobs in SurrealDB (`database/schema/asset.surql`;
  [ir-data-events.md](ir-data-events.md) §4). Remaining open: file GC/refcount,
  the reference spelling, and workspace↔store byte round-trip.
- Rich text inside `text` (markup prop vs component composition).
- Bundle format for interchange/export: zip vs custom binary
  ([ir-project.md](ir-project.md) §1).
- Export fidelity tests between canvas and emitted code.
