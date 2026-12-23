# AI Policy

Using AI (i.e., LLMs) as tools for coding is welcome. A high bar is held for all contributed changes. Contributors are expected to be responsible for any changes they intend to submit.

## AI-drafted artifacts require an authorship disclosure

Issues, pull requests, comments, discussions, releases and other artifacts created on GitHub or other hosts may be drafted with AI assistance, provided the artifact carries an AI-authorship disclosure note as its **first line**, written as a Markdown block quote (the line starts with `>`), in the strict format below, with every field filled in:

> **AI-authorship disclosure:** this {artifact} was drafted by **{agent}** (model `{model}`) and **supervised, reviewed and approved by @{human}**, who takes responsibility for its content per [AI_POLICY.md](https://github.com/ChemisTechlabs/proto/blob/main/AI_POLICY.md).

The fields are:

- `{artifact}` — the artifact type: `issue`, `pull request`, `comment`, `discussion`, `release`.
- `{agent}` — the agent that drafted the artifact (e.g., Vibe Code, OpenCode, OMP).
- `{model}` — the model that generated the text (e.g., `mistral-5-0-flash`, `claude-sonnet-4-5`).
- `{human}` — the handle of the human who supervised, reviewed and approved the artifact and takes responsibility for its content.

The format is identical for every artifact type; only the four fields change, and the policy URL is always absolute so the block renders the same in issues, pull requests and comments. The `>` block quote marker is part of the required format everywhere — issue and pull request bodies, comments, discussions and releases — and a plain, unquoted first line does not satisfy this policy.

The field values are per artifact: fill `{agent}`, `{model}` and `{human}` with the actual tool, model and responsible human of that artifact; never copy another artifact's disclosure note. When a subagent drafts the artifact, record the subagent's model, not the main session's. The issue and pull request templates under `.github/` pre-fill the block: fill in the fields, or delete the block when the artifact is entirely human-authored. Artifacts drafted with AI that lack the note, or carry it with unfilled fields, may be hidden without notice. Commit messages are exempt from this requirement.

## Direct replies to maintainers must be human-written

Issues and pull requests document work; they are not conversations with maintainers, so the disclosure regime above applies to them. Direct replies are different: **AI must not be used to generate direct replies to maintainers.** When a maintainer asks a question, the answer must be written by the human in their own words. **Do not copy responses from the AI when replying to questions from maintainers.** Direct replies believed to be written by AI may be hidden without notice.

If you are opening a pull request, you are expected to be able to explain the proposed changes in your own words — including when the body was drafted with AI assistance under the disclosure regime above.

If you wish to include context from an interaction with AI in your comments, it must be in a quote block (e.g., using `>`) and disclosed as such. It must be accompanied by human commentary explaining the relevance and implications of the context. Refrain from sharing long snippets.

AI is useful when communicating as a non-native English speaker. If you are using AI to edit your direct replies for this purpose, please take the time to ensure it reflects your own voice and ideas.

## Human in the loop

This project requires a human in the loop who understands the work produced by AI. **Autonomous agents are not allowed to be used for contributing to this project**. Pull requests that appear in violation of this will be closed, perhaps without notice.

This policy was adapted from [zed extensions' AI policy], which in itself is an adaption of [ripgrep's AI policy], which in itself is an adaption of [uv's AI policy].

[zed extensions' AI policy]: https://github.com/zed-industries/extensions/blob/main/AI_POLICY.md
[ripgrep's AI policy]: https://github.com/BurntSushi/ripgrep/blob/4857d6fa67db69a95cd4b6f2adda5d807d4d0119/AI_POLICY.md
[uv's AI policy]: https://github.com/astral-sh/.github/blob/c5187e200db51bfe11d56e13053d29bd3793fdd8/AI_POLICY.md
