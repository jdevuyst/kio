---
name: implement-issue
description: Implement an approved GitHub issue and carry its number and completion status from development commits into the published release
allowed-tools: Read, Grep, Glob, Bash, Edit, Write
---

# Implement a GitHub issue

## Proposal review

When starting, resuming or reviewing work, fetch the current title, body
and discussion
with `gh issue view NUMBER --repo OWNER/REPO --json title,body,comments`.
Read the contract, maintainer decisions, handoff and relevant
[private material](../../topics/scratchpad.md#notes-about-issues), including
drafts, supporting files and linked research. If this worktree has no notes,
check the primary checkout and its archive. Report missing access. Reconcile
scope changes with the maintainer before acting on them.

Identify each distinct suggestion, including alternatives mentioned in passing.
For a simple issue a short list is enough. Use existing private notes when
available. Follow the repository's rules for creating notes and keep private
evidence out of public messages. Record the source, who decided, the outcome
and the evidence. Split independent choices, combine duplicates and add new
suggestions as they arise.

Before relying on a private summary as approval, trace the decision to
what the maintainer actually said. Preserve the distinction between a
suggestion and a decision when updating the notes. Label the agent’s own
conclusions and leave unsupported claims of approval open.

- **Open** includes adopted work awaiting implementation or verification.
- **Pending decision** needs a question with a recommendation, tradeoffs and
  alternatives. Continue independent work while waiting.
- **Implemented** points to the change and a check of the requested result.
  For research, cite the findings and the decision.
- **Rejected** cites evidence for declining an optional suggestion or the
  maintainer's decision. Agents can decide routine implementation details.
  Only the maintainer can drop a requirement or defer it to a named destination.
- **Superseded** explains how a replacement meets the original need. Follow
  the replacement through verification.

When reviewing work, derive the requested outcomes from the issue and
private notes before consulting any completion checklist.
Check each against the implementation, its tests and the evidence for
continued maintenance. For example, a working feature and a way to detect
when it needs updating are separate obligations if both were requested.
State any missing sources or unresolved findings. Keep read-only reviews
read-only.

Before claiming completion, using `Issue-complete` or recommending closure,
reread the sources independently of the list. Match each suggestion to a
decision and check each claim against what the candidate actually delivers.
Repeat after changes and against the shipped revision. Missing items, open
work, pending decisions, unsupported conclusions and unresolved replacements
block completion. State any gaps, use the partial reference below and keep
the issue open. A standing checklist can receive a completed item and remain
open.

## Commit references

Use a Git trailer on the commit that delivers the work. Use one line per issue in this repository.

- `Issue: #123` identifies a contribution, including part of a larger issue or a standing checklist.
- `Issue-complete: #123` identifies the change that, together with earlier work, fulfills the whole issue. Use this trailer on the completing commit. A reverted fix has no claim to completion in a release that omits it.

GitHub records a commit that mentions an issue number on the issue’s timeline. Keep these references through [commit consolidation](../prepare-commits/SKILL.md). Keep incidental mentions distinct from delivered work. For issue work that should close at release, use neutral references in commits and PR descriptions and avoid manually linking a PR for automatic closure. GitHub’s [closing keywords and linked PRs](https://docs.github.com/en/issues/tracking-your-work-with-issues/using-issues/linking-a-pull-request-to-an-issue) act when the change reaches the default branch.

The [release skill](../publish-release/SKILL.md#release-issue-updates) verifies the shipped outcome, links the release on each affected issue and closes issues that are complete. Leave that step to the authorized release.
