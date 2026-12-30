# Ripplet RFCs

Big changes go through a short written proposal (an RFC) before code, so the
design is discussed while it is still cheap to change. That keeps the API
coherent, which matters more as more apps depend on it.

## When you need one

* A new public module or concept (a new kind of reactive primitive, a docking system).
* A change to how existing APIs behave, or anything that needs a new major version.
* A change to the stability policy or the supported GPUI versions.

You don't need one for bug fixes, new options on existing builders, docs,
performance work that keeps behaviour, or new widgets that follow existing
patterns. When unsure, open a discussion first.

## How

1. Copy `0000-template.md` to `0000-short-name.md` and fill it in.
2. Open a pull request. Its number becomes the RFC's number; rename the file.
3. Discussion happens on the PR. The maintainer accepts (merges), postpones or
   declines it, with reasons written on the PR.
4. Accepted RFCs are implemented in ordinary PRs that link to them.
