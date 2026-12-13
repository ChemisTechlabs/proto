# AGENTS.md

Project base documents: [README.md](README.md) (what proto is and its architecture) and [AI_POLICY.md](AI_POLICY.md) (AI contribution policy). Read both before changing anything in this repository.

## Rules

1. **All documentation in English.** Every doc file, README, markdown note, and doc comment meant as documentation must be written in English. No exceptions for new files.
2. **Inline unit tests.** Every newly implemented source file must carry its own unit tests inside it — in Rust, a `#[cfg(test)] mod tests` module at the bottom of the same file. Tests live with the code they cover; do not move them into separate test-only files.
3. **AI policy applies.** Follow [AI_POLICY.md](AI_POLICY.md): AI is welcome as a tool, but a human is responsible for every change; no AI-generated comments when talking to maintainers; no PRs from autonomous agents.
