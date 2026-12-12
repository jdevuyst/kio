---
name: implement-issue
description: Implement an approved GitHub issue and carry its number and completion status from development commits into the published release
allowed-tools: Read, Grep, Glob, Bash, Edit, Write
---

# Implement a GitHub issue

Before starting or resuming implementation, fetch the issue’s latest title, body and discussion from GitHub, for example with `gh issue view NUMBER --repo OWNER/REPO --json title,body,comments`. Read them alongside the current contract and the maintainer’s decisions. Reconcile any change in scope with the maintainer before implementing it. Identify the authorized outcome and how to verify it. A research ticket may call for findings and a decision before implementation. A standing checklist can receive a new completed entry while the issue itself stays open.

Implement the agreed scope and exercise its acceptance cases under the repository’s normal change and review rules. Compare the result with the whole issue. For a partial delivery, say what shipped and what remains.

## Commit references

Use a Git trailer on the commit that delivers the work. Use one line per issue in this repository.

- `Issue: #123` identifies a contribution, including part of a larger issue or a standing checklist.
- `Issue-complete: #123` identifies the change that, together with earlier work, fulfills the whole issue. Use this trailer on the completing commit. A reverted fix has no claim to completion in a release that omits it.

GitHub records a commit that mentions an issue number on the issue’s timeline. Keep these references through [commit consolidation](../prepare-commits/SKILL.md). Keep incidental mentions distinct from delivered work. For issue work that should close at release, use neutral references in commits and PR descriptions and avoid manually linking a PR for automatic closure. GitHub’s [closing keywords and linked PRs](https://docs.github.com/en/issues/tracking-your-work-with-issues/using-issues/linking-a-pull-request-to-an-issue) act when the change reaches the default branch.

The [release skill](../publish-release/SKILL.md#release-issue-updates) verifies the shipped outcome, links the release on each affected issue and closes issues that are complete. Leave that step to the authorized release.
