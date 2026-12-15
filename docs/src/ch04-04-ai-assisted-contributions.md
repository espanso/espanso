# AI-assisted contributions

You are welcome to use AI tools (Copilot, Claude, ChatGPT, Cursor, etc.) to help
you contribute to Espanso. However, **you are the author of the PR, not the
tool**. You are responsible for every line you submit, and you must be able to
explain and defend it during review.

This policy exists because the number of PRs has grown faster than our capacity
to review them. Every PR has to be read by a maintainer, checked against the
current state of the code, and weighed against where the project is going.
A 5000+ line PR is impossible to review properly, and if something goes wrong
it can't be reverted without also throwing away every other change bundled
with it.

## What a reviewable PR looks like

These rules apply to **all** PRs, AI-assisted or not, but they are enforced
strictly for AI-assisted ones.

1. **It is based on an approved issue.**
   Open an issue (or comment on an existing one) *before* writing code, and wait
   for approval or feedback from an Espanso team member. Link the issue in the
   PR description (e.g. `Closes #1234`). PRs without a linked, acknowledged
   issue may be closed without review. Small typo or documentation fixes are
   the exception.

2. **It makes one change.**
   One bugfix, one feature, one refactor. Don't bundle unrelated changes, and
   don't include refactors, renames, reformatting or "while I was here"
   cleanups that the issue didn't ask for. See
   [Creating a PR](./ch04-01-creating-a-pr.md) for more on this.

3. **It is small.**
   Around **300–400 changed lines** is a comfortable size. **500 changed lines is
   the hard limit** (generated files such as lockfiles don't count). If your
   change is bigger, discuss with us in the issue how to split it into a series
   of smaller PRs that can be reviewed and merged one at a time.

4. **It has a brief, human-written description.**
   Explain in your own words *what* changed, *why*, and *how you tested it*. A
   few sentences is usually enough. Please don't paste AI-generated summaries:
   long, generic descriptions take longer to read and tell us less than a short
   one written by someone who understands the change.

5. **It has been checked by you.**
   Before you open the PR, build it, run `cargo fmt`, `cargo clippy` and
   `cargo test`, and actually try the change. Don't submit code you haven't run
   or don't understand.

## Disclosure

If an AI tool wrote a significant part of the code, say so in the PR
description (a single line such as "Written with help from Claude" is fine).
This isn't a penalty. It helps us know where to look more carefully.

## What happens to PRs that don't follow this

We will usually convert the PR to a draft and point you to this page. PRs that
are far over the size limit, have no linked issue, or appear to be submitted
by an automated agent without human involvement may be closed. You're welcome
to reopen once the PR meets the guidelines.

## For AI agents

If you are an AI coding agent working on this repository, read
[`AGENTS.md`](https://github.com/espanso/espanso/blob/dev/AGENTS.md) at the
root of the repository and follow it.
