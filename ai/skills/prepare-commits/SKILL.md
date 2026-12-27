---
name: prepare-commits
description: Propose coherent publication commits and concise messages, then consolidate an explicitly approved unpublished range while preserving its final tree, attribution, and published history
allowed-tools: Read, Grep, Glob, Bash, Skill
---

# Prepare commits

Anchor: [`AGENTS.md`](../../../AGENTS.md) § Universal rules — Commits, sign-off, and push; Behavioral contracts cannot be rewritten retroactively. Prepare publication history when asked; ordinary local implementation commits do not automatically invoke a rewrite. A push/release request alone does not authorize consolidation or DCO sign-off.

## Propose the range and groups

Authenticate the working-tree state, intended branch/remote and published boundary. Inspect local and remote branches/tags and relevant other publication destinations; an upstream tracking ref alone does not establish that commits are unpublished everywhere. Use read-only remote queries when needed. Normally consolidate unpublished history. For a repair to a candidate already on `main`, follow the [unreleased-candidate policy](../publish-release/SKILL.md#repairing-an-unreleased-candidate). A shared-development-branch rewrite likewise needs explicit approval of its exact range, refs and dependent-consumer handling. If the boundary is uncertain, identify the uncertainty for the user before mutation.

### Check recent validation

For release work, first [settle dependency and tool versions](../publish-release/SKILL.md#settle-dependency-and-tool-versions).
Reuse recorded decisions when the inputs still match. Ordinary commit
preparation does not start a release review.

Before proposing commits, tell the user which recent checks still apply,
what they covered and what remains open. Compare the source, tools and
workloads with the proposed changes. Reuse applicable results without asking
again. For missing coverage, run checks already requested and offer the rest
in this order by default.

1. **Audit.** Recommend a [thorough audit](../audit/SKILL.md#choose-a-mode)
   for release preparation and a standard audit for routine development.
   Follow any existing choice. After a recent audit, focus on subsequent
   changes and their effects on other areas.
2. **Performance.** If compiler, tooling or generated program performance could
   change, suggest [improve-performance](../improve-performance/SKILL.md) for
   the affected workflows. Compare after audit fixes. Capture the baseline
   earlier if a fix could change the workload or erase the comparison.
   Recheck the audit areas affected by performance fixes.
3. **Local CI.** Choose [coverage](../../topics/local-ci.md#local-gate-coverage)
   here. Run the focused checks the changes require. Offer a broad local
   run if it would add useful evidence. Explain which cases, backends and
   versions it would exercise, including any independent verifiers. Wait
   for the user's choice before starting an additional broad run. Honor
   earlier choices without asking again.

If a relevant compiler is unavailable locally, offer to run the affected cases
with [run-container-ci](../run-container-ci/SKILL.md) alongside or in place of the local run. Explain which coverage
that adds. Record the agreed scope, tested inputs, results and remaining
checks with the preparation plan. Carry that decision through push and
release. Required hosted checks remain separate.

### Group the changes

Inventory subjects, authors, net diffs and dependencies economically. Prefer far fewer large coherent commits while keeping the major outcomes below separate. Other related fixes, optimizations and refactors can share one reviewed outcome; separate unrelated compiler/CI changes when useful. Local checkpoint or finding counts do not dictate publication commit counts. Include paired specs/docs/tests/migrations with their implementation, and retain mandated metadata such as Host API stability transition trailers. Reorder within the proposed unpublished range when useful, preserving dependencies and meaningful intermediate states; do not hide unsupported partial work or erase behavioral authority.

Each major new feature or major change gets its own standalone publication
commit; new backends always qualify.
Keep its related implementation fixes/refactors and paired specs, docs, tests
and migrations together. Do not combine separate major outcomes or fold
unrelated work into their commits. Shared prerequisites may precede them in
separate coherent commits; keep the sequence dependency-safe. Classify by the
meaning of the change, not a line-count threshold or the number of checkpoints.

Each blog post gets its own standalone publication commit. Include only that
post and its directly required assets or harnesses, not other posts or unrelated
release, implementation or documentation work. Revisions to a published post
also stay separate from unrelated changes.

Inventory issue references alongside attribution. Apply the [proposal review](../implement-issue/SKILL.md#proposal-review) before grouping and verify the consolidated tree against it. Carry the [issue trailers](../implement-issue/SKILL.md#commit-references) onto the consolidated commits that deliver the corresponding work. Review earlier plain references and preserve their meaning. Compare the old and new issue lists by group as part of the final trailer check. Combining, splitting or reverting work can change which commit completes an issue; justify that against the final tree. A partial fix or standing checklist keeps its contribution reference.

Present a concrete old-to-new grouping, boundary, order and proposed messages before execution, identifying the major outcomes that receive standalone commits. Subjects are short and name salient features, breaks, fixes, optimizations or refactors; bodies add only necessary technical impact, rationale and validation. Never put session links, scratchpad/evidence paths, orchestration or private context in messages. Relevant public technical references and required attribution/metadata remain appropriate. Keep detailed authority/review receipts separately available to the reviewer.

Show the Git author and co-author trailers for each proposed commit. Collect the original authors and co-authors from that group’s inputs. When splitting a change, credit contributors on each part they authored. Recover known credits missing from older checkpoints from the work record and flag uncertain identities in the plan.

Keep a trailer for each human co-author and one per contributing agent type. Use the repository’s established identities, including `Co-authored-by: Claude <noreply@anthropic.com>` and `Co-authored-by: Codex <noreply@openai.com>`. Group model labels and instances under their agent type. A change authored by both carries both trailers. The DCO sign-off separately records certification.

Identify branches/worktrees/tags and later tasks that depend on old commits; propose how their references and evidence remain usable. State the recovery archive, author/committer timestamp policy, verification plan and any uncertain merge/reorder boundary. Ask for explicit approval of this exact rewrite range/grouping/order/messages; until approved, return the proposal without creating commits, rewriting refs or changing worktrees. A proposal-only request ends here.

## Check release history

Local development branches may contain merges. Flatten them during approved
consolidation. Include changes made while resolving conflicts, preserve
attribution from both sides and verify the final tree. A first-parent log
can hide work that needs to be included.

Never propose or perform a rewrite of a published release or its ancestors.
Keep every published tag at its original object ID and each released source
commit in the ancestry of `main`. Correct released code in new commits.
Only an unreleased suffix can qualify for the
[repair procedure](../publish-release/SKILL.md#repairing-an-unreleased-candidate).

For preparation, publication review, push and release, verify the complete
candidate range. Use the authenticated source commit of the preceding release
as the base, even when a candidate was already pushed. For a first release
use `first-release` and inspect the entire history. For a separate development
push check the whole outgoing range from its verified base. A new branch
needs an explicit base. Verify the release refs and ancestry separately
against the published records. Resolve missing history before proceeding.

```sh
check_release_history() (
    export GIT_NO_REPLACE_OBJECTS=1
    shallow=$(git rev-parse --is-shallow-repository) || exit 1
    test "$shallow" = false || exit 1
    tip=$(git rev-parse --verify --end-of-options "$2^{commit}") || exit 1
    if test "$1" = first-release; then
        range=$tip
    else
        base=$(git rev-parse --verify --end-of-options "$1^{commit}") || exit 1
        git merge-base --is-ancestor "$base" "$tip" || exit 1
        range=$base..$tip
    fi
    merges=$(git rev-list --merges "$range") || exit 1
    test -z "$merges" || {
        printf 'Merge commits in publication range\n%s\n' "$merges" >&2
        exit 1
    }
)
```

Run `check_release_history "$base" "$tip"` on the prepared result, including
after signing or replacing commits. A failure blocks publication. Preserve
the original refs and return to preparation for any necessary changes.

## Preserve published blog revisions

Start with the proposed rewrite range. Inspect its commits and paths with
`git log --full-history --name-status --find-renames <base>..<old-tip> -- docs/blog/`,
including earlier names for a renamed post. If it contains an addition or edit
already pushed to GitHub `main`, determine which revisions of that post reached
readers before approving the grouping.

Inspect the relevant successful `github-pages` deployments from standalone
website and release workflows. Paginate the environment's deployments and
their status histories. A deployment marked inactive can have an earlier
success. Confirm which source revision supplied the deployed artifact. Compare
the post's blob there (`git rev-parse <source>:<path>`) with its path history
to identify the original commit that supplied each deployed revision. Follow
renames and distinguish a later restoration of the same bytes from the earlier
edit. Record the deployment and the supplying commit for each affected revision,
including revisions since replaced on the site.

Keep every supplying commit reachable by its original ID from `main`. If the
deployment history or the source of a revision cannot be established cheaply
and reliably, protect the affected commits that added or edited the post on
GitHub `main`. A later edit awaiting its first deployment remains eligible for
regrouping under the ordinary shared-history approval rules. Plan the rewrite
after the protected commits or use a follow-up commit. Corrections to a post
follow the [blog editorial rules](../../topics/docs.md#blog-posts).

Check `git merge-base --is-ancestor <supplying-commit> <proposed-tip>` for
every protected ID before updating `main`, then repeat against the verified
remote `main` tip after the push. A tag, an archive or a replacement commit
with identical post contents can survive even when this ancestry check fails.

## Execute only the approved preparation

Use one local recovery archive per consolidation, named
`archive/pre-consolidation-YYYY-MM-DD` using its UTC start date. For a distinct
consolidation whose name is occupied, append the first unused `-2`, `-3`, etc.
Preserve the original tip before rewriting. With explicit approval, an existing
branch preserving that history may be renamed and reused as the archive.
Follow-up amendments to the same consolidation reuse that archive: append
recovery checkpoints for additional approved edits and retain the intervening
prepared tips in its ancestry rather than replacing its history or creating
another archive. Keep the archive local unless publication is explicitly
requested; identify it in the proposal and completion report.

Recheck the frozen source/ref state and publication boundary. Preserve recoverable original refs and the approved old-to-new grouping BEFORE rewriting; record the actual new commit-hash mapping during and after execution. Keep dependent branches and historical evidence intact under the approved dependency plan. Use an isolated preparation branch/worktree when needed. Apply only the approved plan, retaining the exact final tracked tree, file modes and symlinks; stop for a revised decision if conflicts or dependencies require a different grouping, order or source change. Preserve every released revision and all shared history outside the explicitly approved range.

Compare the Git author and parsed co-author trailers of each new commit with its approved group. Authenticate final tree identity against the frozen original and review the resulting commits with [`review-commits`](../review-commits/SKILL.md). Reuse applicable prior authority and validation receipts; a history-only rewrite does not require repeating every old semantic audit or full matrix by default. Check new merge/conflict resolutions and changed intermediate boundaries proportionately. Every commit presented as independently valid needs appropriate checks for that state; unchanged final-tree evidence is not proof that reordered intermediates are valid. Follow [`local-ci.md`](../../topics/local-ci.md) for actual checks and clearly distinguish reused evidence from new execution. Unverified authority remains blocking despite tree equality.

Report the approved range, original/archive refs, new commits/mapping, tree identity, intermediate/final review and validation, and any dependency holds. Consolidation never grants publication authority. Do not add DCO trailers at local commit creation. Only separately authorized push preparation may sign with the real certifier's identity and DCO agreement, preserving authorship; otherwise hand off unsigned prepared history to [`push-it`](../push-it/SKILL.md).
