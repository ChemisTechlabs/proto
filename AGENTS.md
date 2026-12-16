# AGENTS.md

Project base documents: [README.md](README.md) (what proto is and its architecture) and [AI_POLICY.md](AI_POLICY.md) (AI contribution policy). Read both before changing anything in this repository.

## Rules

1. **All documentation in English.** Every doc file, README, markdown note, and doc comment meant as documentation must be written in English. No exceptions for new files.
2. **Inline unit tests.** Every newly implemented source file must carry its own unit tests inside it — in Rust, a `#[cfg(test)] mod tests` module at the bottom of the same file. Tests live with the code they cover; do not move them into separate test-only files.
3. **AI policy applies.** Follow [AI_POLICY.md](AI_POLICY.md): AI is welcome as a tool, but a human is responsible for every change; no AI-generated comments when talking to maintainers; no PRs from autonomous agents.
4. **Project application in GitHub Projects.** All tasks and work items for this project are tracked in the [Proto GitHub Project](https://github.com/orgs/ChemisTechlabs/projects/8); do not use any other tracker.
5. **docs/ is the normative IR spec; keep the layers in sync.** The pages under docs/ define the IR, src/ implements it, and examples/ holds load-bearing fixtures parsed by the unit tests. Change the layers together: a spec change updates the docs tables, the src structs, and the fixtures; a fixture change keeps the docs examples that mirror it accurate. Fixture sample data is English, like the docs.
6. **RON/JSON twin fixtures carry the same document.** `examples/component-catalog-ir/catalog.json` is the storage twin of `catalog.ron`; the test suite proves the pair parses to the same typed document. Mirror every edit into both files, or regenerate the JSON from the RON.
