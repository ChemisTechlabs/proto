# AGENTS.md

Project base documents: [README.md](README.md) (what proto is and its architecture) and [AI_POLICY.md](AI_POLICY.md) (AI contribution policy). Read both before changing anything in repository.

## Rules

1. **All documentation in English.** Every doc file, README, markdown note, and doc comment meant as documentation must use English. New files: no exceptions.
2. **Inline unit tests.** Every newly implemented source file must contain its own unit tests. Rust: `#[cfg(test)] mod tests` module at bottom of same file. Tests stay with code they cover; do not move them to separate test-only files.
3. **AI policy applies.** Follow [AI_POLICY.md](AI_POLICY.md). AI welcome as a tool; a human responsible for every change. AI-drafted issues, PRs and comments must carry the AI-authorship disclosure note as their first line. No AI-generated direct replies to maintainers. No PRs from autonomous agents.
4. **Task tracking in native issues.** Track all project tasks and work items in host's native issue tracker (GitHub Issues on GitHub). Do not use GitHub Projects or any other external tracker.
5. **docs/: normative IR spec; keep layers in sync.** docs/ pages define IR; src/ implements it; examples/ holds load-bearing JSON fixtures parsed by unit tests. Change layers together: a spec change updates docs tables, src structs, fixtures; a fixture change keeps docs examples that mirror it accurate. Fixture sample data English, like docs; proper nouns (person, city, company names) may keep original spelling. JSON only document format. Single combined JSON Schema generated from src structs (`proto schema`), committed at `schemas/ir.schema.json`. A test fails when committed schema drifts from generated one; another validates every fixture against it.
6. **Schema and fixtures sync with structs.** Every IR struct derives `JsonSchema` and has its own `$defs` entry in `schemas/ir.schema.json`. Primitive node props: tagged per-primitive struct (`"props": {"button": {...}}`); most props optional properties, with documented required exceptions — `text.content`, `image.src`, `radio.group`/`radio.value`. Styles: `Style` struct with all-optional keys. Component instances keep props map validated against `props_schema`. Edit structs; regenerate schema in same change. Optional `$schema` editor/AI validation hint: file root, next to root kind tag — never inside tag. Generated schema declares it an allowed property on every root branch.
7. **Changelog: updated only at release.** `CHANGELOG.md` is written exclusively at release time, listing features and bugfixes shipped in that release. Do not record transitory or intermediate changes during development. Track in-progress work in the issue tracker, not in the changelog.
8. **Formatting and linting.** Format all supported files with `oxfmt` (JSON, Markdown, JS/TS); lint JS/TS sources with `oxlint` before committing. Both tools installed on maintainer machine. oxfmt has no Rust parser; Rust sources use `cargo fmt`. oxlint currently finds no JS/TS sources in this repository. `schemas/ir.schema.json`: generated artifact. Regenerate with `proto schema`; format with `oxfmt` through `just schema`. Never edit or hand-format it.
9. **README.md: concise project overview.** Covers only: what project is, what it implements (current status at a high level), build and run, contribution. Feature dumps, per-feature implementation detail, logs of executed tasks, wave/iteration references, and change history do not belong in README.md. Record those instead in `docs/` (normative specification and architecture decisions) or issue tracker (task tracking). `CHANGELOG.md` is written only at release time (see rule 7). Updating README.md: delete detail violating this rule instead of carrying it forward. Keep it short; point to documents holding the detail.
10. **Run `just clean` at end of every implementation.** When a single objective task (one implementation) finishes, always run `just clean` to remove build artifacts and target directories. Accumulated artifacts have already caused high disk usage. Cleanup mandatory, not optional.

<!-- entire-agent:begin -->

Read .entire/agent-guide.md for repository workflow, source inspection, and verification guidance.
@.entire/agent-guide.md
<!-- entire-agent:end -->
