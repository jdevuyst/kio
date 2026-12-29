---
name: audit-issues
description: Check public project proposals against their documented scope, published releases and standing checklist status
allowed-tools: Read, Grep, Glob, Bash
---

# Audit project issues

Read [issue guidance](../../topics/issues.md). Inspect the relevant open and closed issues in the project tracker. Distinguish ordinary proposals, completed work, and standing checklists.

- Project-authored proposals should explain the problem and identify illustrative designs as such. Report private working notes or inaccessible links in a project-authored description. When reviewing an issue update, compare the published revision with the wording authorized for publication and its local snapshot, if present. Check that any affected implementation notes reflect the edit. Private deliberations and pending drafts are expected to differ from the live issue.
- Check that a proposal names the improvement in its title and explains any design alternatives in the body. A question in the title fits only when the issue asks whether to make the change at all.
- When reviewing issue creation, check that the draft included a label recommendation and the published labels match the maintainer’s decision. For labels that affect automation, verify the stated effect against the current workflow. If the decision record is unavailable, report that limit.
- For issues with local material, compare their live state with the [issue notes and archive](../../topics/scratchpad.md#notes-about-issues). Check that closed issues are archived, reopened issues are back with active work, and moved snapshots, supporting files and links can still be followed.
- In private issue notes, trace decisions to their sources. Flag a suggestion recorded as approval, an agent’s inference presented as an observation, or a recommendation attributed to the maintainer. Check that summaries and handoffs preserve these distinctions. Report missing evidence as an open question.
- Trace a claim that a feature shipped to the published tag, its specifications and checks. Flag a prematurely closed issue or a shipped, fully satisfied issue left open. Check partial deliveries and standing issues against their own scope.
- Check that shipped backends have the corresponding box marked in the [host-language checklist](https://github.com/jdevuyst/kio/issues/4). Use the release guide’s [publication procedure](../publish-release/SKILL.md#publish-and-verify) for the applicable timing.

Reconstruct the [proposal review](../implement-issue/SKILL.md#proposal-review) from the live issue, discussion and private notes before reading the recorded conclusions. Check that the review covered both sources. Flag a maintenance requirement marked complete solely on evidence that a feature worked once. Look for an overlooked alternative in a supporting note, an unaddressed later addition, an unsupported rejection, a replacement still open, a pending decision and work absent from the tag. Each prevents a completion claim. Distinguish a verified result or documented resolution from a contribution that leaves work outstanding.

For a release with issue-backed changes, sample its [commit references](../implement-issue/SKILL.md#commit-references) and follow them to the published version named on each issue. Check a complete and a partial or standing issue when available. Look for an issue closed on merge before publication, a lost reference after consolidation, a duplicate release notice, and a completion claim reverted before shipping. Workflow-maintained incident alerts have their own closure rules.

Report the issues and releases examined, any discrepancies and the limits of available evidence. Follow the [audit repair policy](../../topics/audit-fix-mode.md) when acting on findings.
