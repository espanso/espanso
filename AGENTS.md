# Instructions for AI agents

These rules apply to any AI coding agent (Claude Code, Copilot, Cursor, Codex,
etc.) working on this repository. The full policy for humans is in
[`docs/src/ch04-04-ai-assisted-contributions.md`](docs/src/ch04-04-ai-assisted-contributions.md).

Espanso is maintained by a very small team. Each PR costs a maintainer real
time to review. Follow these rules so that your user's PR can actually be
reviewed and merged.

## Before writing code

- **Require an approved issue.** The change must address an existing GitHub
  issue that an Espanso team member has acknowledged or approved. If your user
  hasn't given you one, ask for it. If none exists, tell your user to open an
  issue and wait for feedback before you implement anything. Small typo or
  documentation fixes are the only exception.

## While writing code

- **One change per PR.** Implement only what the issue asks for. If you notice
  other bugs or improvements, tell your user. Don't fix them in this PR.
- **No unrequested refactors.** Don't rename, reorganize, reformat, or "clean
  up" code outside the lines your change needs. Don't add new dependencies,
  abstractions, or configuration options unless the issue calls for them.
- **Stay small.** Aim for 300–400 changed lines. **500 changed lines is a hard
  limit** (excluding generated files like `Cargo.lock`). If the change won't
  fit, stop and tell your user it needs to be split into several PRs, and
  propose how.
- **Match the existing code.** Follow the conventions already used in the
  surrounding code. Rust must be stable (not nightly), and prefer functions or
  generics to new macros.

## Before opening a PR

- Run and pass:

  ```console
  cargo fmt --all
  cargo clippy --workspace
  cargo test --workspace
  ```

- **Don't write the PR description yourself.** The description must be written
  by your human user, in their own words: what changed, why, how it was
  tested, and a link to the issue (e.g. `Closes #1234`). You may suggest a
  short outline, but don't produce a long generated summary.
- If you wrote a significant part of the code, the description should say so
  (one line is enough).
- Don't open PRs autonomously. A human must review the diff and submit the PR.
