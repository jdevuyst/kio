---
name: push-it
description: Verify prepared publication history, contract authority, checks and authorized DCO sign-off before an explicitly requested push
allowed-tools: Bash, Skill
---

# Push it

Pre-push gate: nothing reaches the remote unchecked, unreviewed, unauthorized, or unsigned. The pre-push `review-commits` pass surfaces behavioral-authority blockers and AGENTS.md pairing gaps (spec / docs / tests / version-mirror updates that should accompany an implementation change) before the push goes out.

## 1. Preflight

Authenticate the intended remote, destination and exact push range, including commits introduced through merges. With no upstream, resolve the actual destination and its published tip rather than using `main..HEAD` as a substitute. Surface dirty work and ask which committed revision is intended; do not automatically include, stash or commit it. A dirty tree cannot supply validation for a different committed candidate.

Verify that the range has coherent publication commits, concise accurate messages and no session links under AGENTS.md. If preparation is missing, route to [`prepare-commits`](../prepare-commits/SKILL.md), present the necessary plan and request rewrite authority; a push request does not automatically authorize rewriting history.

Check DCO before running additional tests. Every commit reaching a pull request or remote main must carry a real `Signed-off-by: Name <email>` trailer. If missing, stop and report the range and needed certification; ask for explicit sign-off authority and the real certifier's identity/agreement, rather than signing automatically. Only when that push-preparation authority is already explicit may the agent add the requested trailers, preserving authorship and authenticating the resulting range/tree. Never infer DCO authorization from a general push request or add it at ordinary local commit creation.

Before signing commits that introduce or change blog posts, require a successful
[`review-blog-post`](../review-blog-post/SKILL.md) result matching their final
post contents and relevant compiler context. Resolve missing or stale review
before sign-off; a pre-existing DCO trailer does not waive this gate.

## 2. Verify coverage of the outgoing changes

Check the [preparation decision](../prepare-commits/SKILL.md#check-recent-validation)
against the actual outgoing range. Confirm the agreed checks and required
focused tests passed on applicable inputs. Reuse those results. Pushing
does not trigger another offer or run of the local suite.

If coverage is missing, test the affected behavior. If the range changed
enough to warrant a different plan, explain the gap and revisit only that
decision. For a [release repair](../publish-release/SKILL.md#repairing-an-unreleased-candidate)
assess the delta from the tested candidate. Block the push on unresolved
failures or missing required evidence.

## 3. Run review-commits

Invoke the `review-commits` skill on the authenticated outgoing range, normally `@{u}..HEAD` when that matches the intended destination. If it surfaces an **unverified** normative delta, stop until the prior authority record is identified; if no prior authority exists, classify it as unauthorized. If it surfaces an **unauthorized** delta, remove or revert that delta from the push range. A later user decision may authorize a new work unit, but the retained implementation is then an unlanded proposal that must receive a fresh contract review and every required spec, docs, regression-test, and CI gate before it can re-enter the push range. Pairing gaps, unauthorized scope expansion, partial work, failed tests, and mandatory hygiene defects are blockers: fix them, narrow the range, or meet the repository's explicit incremental-slice contract. A request to proceed does not waive these gates.

## 4. Push

Reauthenticate the destination and prepared/reviewed candidate; verify the exact outgoing range is fully signed off. Refuse an unsigned remote-main range. If the remote changed, reconsider range, publication boundary and applicable evidence before pushing; do not overwrite it. A clean tree or successful check never supplies rewrite, DCO or publication authority.

Run the [release history check](../prepare-commits/SKILL.md#check-release-history)
against the exact signed tip before pushing. For a release use the previous
release as the base. A fast-forward can still introduce a merge. Reject
a merge or missing published ancestor, including on a leased update.
Verify the actual remote result against the same base afterward.

Push only the resolved candidate to the explicitly requested remote/destination.
No `--force`. An exact `--force-with-lease` requires a separately approved
range/ref/dependent-consumer plan: either a shared development branch, or the
suffix of a shared branch covered by the [unreleased-candidate repair policy](../publish-release/SKILL.md#repairing-an-unreleased-candidate).
For a release repair, recheck channel occupancy and match the remote tip to the
approved lease immediately before pushing. When the approved rewrite includes
blog changes on `main`, run the [published blog ancestry check](../prepare-commits/SKILL.md#preserve-published-blog-revisions)
before the push and against the actual remote tip afterward.
