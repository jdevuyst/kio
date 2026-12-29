---
name: audit-github
description: Check .github/ and ci/ consistency — workflow→script references, CONTRIBUTING/template mirror set, CODEOWNERS, ci/ bucket organization, least-privileged pull_request_target workflows
allowed-tools: Read, Grep, Glob, Bash
---

# GitHub config audit

Anchors: [`ai/topics/repo-layout.md`](../../topics/repo-layout.md)'s `.github/` and `ci/` entries, AGENTS.md's irreversible-publication-last release rule, and [`ai/topics/contributing.md`](../../topics/contributing.md)'s contribution-policy mirror set. This skill verifies those automation and policy contracts remain internally consistent.

## 1. Workflow → script references

For each `.github/workflows/*.yml`:

- Verify the bootstrap and the commands each workflow invokes against the checkout.
- Compare `kio-ci test profile show NAME` with each platform’s installation,
  active environment and selection. For `linux-ci`, use a fixed seed to check
  all four combinations of sampled and full implementation and case coverage.
  Compare previews with explicit arguments. Leave the execution-only
  `--no-history` out of previews. Confirm that a full backend draw retains
  tool version sampling and a full case draw removes the dynamic verifier cap.
- Check that Linux restores the Rust tools before bootstrap, derives the other
  cache keys with that launcher, and installs both the development set and
  the additional test versions before saving any toolchain archive.
- For `macos-ci` and `windows-ci`, a full dispatch expands only `golden-compile`.
  Check both macOS documentation selections. `kiodoc` runs the fixtures.
  `docs/package` checks the documentation tree and snippet formatting.
  Check argument forwarding with an omitted seed and a seed containing spaces.
  On every platform verify that an install or test failure fails the step.
- Tool installation versions match what ai/topics/local-ci.md says ("Tool requirements match what `.mise/config.toml` / `.mise/mise.lock` pins."). If the README or AGENTS.md names specific versions, confirm.
- Trace scheduled and default manual coverage through the effective `kio-ci test run` arguments to each corpus owner: implementation sampling and case sampling are independent axes. Check actual selectors, caps, fixed verifiers, and narrowed-out invariant routing against [`local-ci.md`](../../topics/local-ci.md), not step names or labels. Use executable forwarding evidence and bounded case/implementation counts when the wiring is uncertain.
- Account for generated-program count separately from corpus case sampling. Keep the dynamic-Prime verifier's smoke policy distinct from ordinary loader goldens and the loader POC, which follow their own corpus policies.
- Tool provisioning covers every mandatory check's dependencies, including availability-driven host tools outside a runtime selection. A command or shim on `PATH` does not prove that the repository-pinned version is installed; trace the installation closure before the checks run.
- Follow local composite setup actions into the same provisioning owner used by
  checkout/container setup. Native environment options, child-manager pins,
  exact executable origins and process-local activation must survive export to
  later steps. Cache restore precedes complete setup/verification; cache save
  follows every requested environment, including delegated tools.
- Review [hosted caches](../../topics/ci-development.md#cache-hosted-builds).
  Compare archive paths with the actual producers and consumers on each
  OS. Check restore prefixes, cold setup and warm validation. Look for
  unused archives, per-run keys and paths containing private state.

Conversely, every standard check in `ci/src/checks` must be reachable from
`ci.yml` through their owning gate. Release-only and opt-in consumer helpers
under `ci/infra/` instead need an explicit owning workflow or skill route;
they need not publish artifacts or launch containers during ordinary CI.
Full analyses under `ci/reports/` run on request through `kio-ci report`.
Check their [audit routes](../audit-reports/SKILL.md) and CI smoke coverage.

### Release follow-up commits

Check that the [release procedure](../publish-release/SKILL.md#report-follow-up-commits)
calls out all commits made during closeout. Compare the final summary
with actual commits across affected branches and verify publication
status independently of the release tag.

### Hosted warnings

Verify [warning review](../publish-release/SKILL.md#review-hosted-warnings)
against both job logs and annotations. Include a successful job with a
log-only warning. Trace the disposition of recurring warnings, check
whether fallbacks preserved the promised coverage and verify any fix
on the affected path.

### Tests and Checks timeouts

Recompute the [hosted test limits](../../topics/ci-development.md#set-hosted-test-timeouts)
from completed jobs on the preceding release. Separate platforms and
coverage choices. Check that a cancellation, early failure or queue delay
was not used as a successful run time. Review timeouts as lower bounds.
Compare the [closeout receipt](../publish-release/SKILL.md#review-hosted-ci-timeouts)
with the next release's workflow. Catch a missed increase and any
automatic reduction. A successful job counts even if a sibling timed
out. Preserve limits for workloads without a successful measurement.
Confirm scheduled defaults and manual full or mixed selections, including
the platform matrix, with the workflow expressions.

## 2. Contribution-policy mirror set

Check that issue, PR and comment guidance preserves both parts of `AGENTS.md`'s
GitHub-post approval gate: explicit authorization for the particular external
action and approval of the exact text, including titles. A workflow must not
turn discussion of a possible post or approval of a draft into permission to
publish it. One clearly stated approval can cover both requirements. An approved
issue or PR does not authorize a follow-up comment; a finding or general request
to track work supplies neither missing approval. Include
[release notices and checklist edits](../publish-release/SKILL.md#release-issue-updates)
when checking a bundled approval.

`CONTRIBUTING.md`, `.github/ISSUE_TEMPLATE/*`, `.github/PULL_REQUEST_TEMPLATE.md`, `.github/workflows/pr-auto-close.yml`, `.github/workflows/pr-policy-check.yml`, `.github/workflows/contrib-run.yml`, and `test-data/contrib/README.md` form a single policy mirror set — see [`ai/topics/contributing.md`](../../topics/contributing.md) for the canonical statement of what propagates between them. Read all seven and check:

- The required-fields and checklists in the templates match what `CONTRIBUTING.md` says contributors must do.
- DCO sign-off requirement is mentioned where appropriate.
- Any process change in `CONTRIBUTING.md` (acceptance policy, contrib-lane shape, reproducer shape) is reflected in the templates.
- `pr-auto-close.yml`'s triggers, grace period, bot-author exemption, and contrib-lane exemption (path prefix + **either** a linked issue **or** a follow-up to a case directory that already exists on the base branch) match what `CONTRIBUTING.md` and the PR template say will happen to PRs, sanctioned and unsanctioned.
- Any human-readable statement of the automation's **timing** — the PR template's and `CONTRIBUTING.md`'s "immediately when it's opened or updated" / "weekly scan (Mondays at 06:00 UTC)" / "at least 48h old" — matches the actual mechanics: the `pull_request_target` event `types:` (opened/reopened/synchronize — note there is no `edited`, so "open/edit" phrasing is wrong), the `schedule:` cron (`0 6 * * 1` = Monday 06:00 UTC), and the grace-period constant (`ageThresholdMs`) in `pr-auto-close.yml`. A prose day/time or "immediately on _event_" claim that names an event the workflow doesn't fire on, or a cron the workflow doesn't use, is drift.
- The contrib-lane naming scheme (`<github-username>-<issue#>`) and case contract agree across `test-data/contrib/README.md`, `CONTRIBUTING.md`, the "Contribute an example program or library" issue template, and the contract validation in `ci/src/corpus/contrib.rs`.
- `pr-policy-check.yml` and `pr-auto-close.yml` encode the same _keep-open_ decision — contrib path prefix; a linked issue **or** a follow-up to a case dir already on base; or the `accepting prs` label. The **follow-up exemption in particular must match**, or a valid follow-up passes policy-check yet gets auto-closed (that exact mismatch was a real bug). `pr-policy-check.yml` additionally enforces owner-only follow-ups (dir owner == PR author); `pr-auto-close.yml` deliberately does not gate on ownership (a non-owner follow-up gets a failing check but isn't spam, so it stays open). The file-level contract subset `pr-policy-check.yml` validates matches what `ci/src/corpus/contrib.rs` enforces.
- The **execution-file rule** (exactly one of `run.args` / `run.sh` / `run.test-only`, no other `*.sh`) and the **file allowlist** agree across `ci/src/corpus/contrib.rs`, `pr-policy-check.yml`'s `ALLOWED_FILES`, and `Mode::read` in `ci/src/corpus.rs`. The **`test-contrib` run flow** is consistent: `pr-policy-check.yml` strips `test-contrib` on `synchronize` and warns on a `run.sh` / `KNOWN_FAILING` case; `contrib-run.yml` fires only on the `test-contrib` label, re-checks the label-adder's write permission, **requires the PR to already carry the `contrib case` label** (so it runs only what `pr-policy-check` validated, not merely what a maintainer clicked), **re-asserts that every changed file is under `test-data/contrib/`** at the run SHA (it builds `kio-ci` from the PR checkout, so a non-lane-confined PR must never reach the run steps), and checks out the approved head SHA. Label names are identical across the workflows. **Dropping either the `contrib case` gate or the confinement re-check is a security finding, not mere drift** — the runner would then execute attacker-controlled repo scripts under the base-repo token.
- **`pr-policy-check.yml` accepts every valid case** — it must not reject a case the corpus considers valid. Cross-check its rules against the live corpus and the canonical validator: every top-level filename that appears in any `test-data/contrib/*/` case is in `pr-policy-check.yml`'s `ALLOWED_FILES`; every contract clause `ci/src/corpus/contrib.rs` enforces (exec-file set, `KNOWN_FAILING`, library laws, no `input.stdin` or `IS_KIO_PRIME` for `run.test-only`, stderr policy, `<pkg>.pkg.kio`, owner naming) has a matching clause in `pr-policy-check.yml`, and vice-versa. A clause or allowed file added to the corpus/validator but missing from the PR check would false-reject a valid contributor PR — a finding. For each marker required to be empty, verify that both the workflow self-test and the native validator exercise empty and nonempty files. Check that both reject empty and comment-only `expected.stderr.grep` files and accept a pattern after comments.
- **Least privilege on the `pull_request_target` workflows.** `pr-policy-check.yml`, `pr-auto-close.yml`, and `contrib-run.yml` run with the base-repo token against untrusted fork PRs, so each `permissions:` block must grant only what the workflow's API calls actually use. Cross-check the declared scopes against the `github.rest.*` / `github.graphql` calls: label and comment mutations go through the **issues** API (`issues: write`), `pulls.listFiles` / `getContent` need only **read**, and `pulls.update` (the close) needs `pull-requests: write`. A `write` scope with no corresponding write call is over-broad — flag it (e.g. a policy-check that only labels/comments should declare `pull-requests: read`). The check is bidirectional: a call whose scope is **not** granted is under-privileged and 403s at runtime — e.g. reading a PR's labels via `issues.listLabelsOnIssue` needs `issues: read`, whereas `pulls.get` returns the same labels inline under `pull-requests: read`; prefer the latter so a runner that touches no issues can hold no `issues` scope. Also confirm each such workflow's checkout, if any, uses `persist-credentials: false` and no `actions/checkout` runs before the confinement gate.

## 3. CODEOWNERS

Read `.github/CODEOWNERS`. Verify:

- Every path pattern resolves to at least one actual file or directory.
- Every team / user mentioned exists (cannot fully verify locally — flag any that look suspicious).
- The patterns cover the major repo regions (specs/, kio-rs/, ci/, docs/, test-data/).

## 4. CI organization

Follow [the repository layout](../../topics/repo-layout.md). Verify that
each hosted job uses the same profile a contributor can run locally.

- Check that every launcher check and report has a registered entry.
  Run `kio-ci exec cargo test --locked --manifest-path ci/Cargo.toml --test inventory`.
  Compare the expanded profiles with the workflow calls. Look for an
  independently maintained list of checks in the workflow that can drift.
- Compare the standard check inventory with `kio-ci test preview --profile=linux-ci`. Account for platform exclusions and explicit-only checks.
- Compare `kio-ci report list` with the report inventory. Ordinary tests check the harnesses without running the full analyses.

## 5. Other workflows

Compare every workflow with the inventory in ai/topics/repo-layout.md and confirm
its actual purpose, triggers and lifecycle. Flag unlisted workflows and temporary
recovery machinery retained after its stated purpose has ended.

Check the link workflow’s current report against the checkout. Verify local
links in root Markdown, specs, documentation and evidence, including links to
tools that have moved. For a historical result, point readers to the source
that was measured when known. Label any reference snapshot used instead.
Leave the automated alert’s lifecycle to the workflow.

### Publication dependencies and artifact identity

- Verify the early manual fresh-installer path in `prepare-release.yml` and its
  mandatory release-skill receipt reconciliation. It uses empty owned manager,
  download and install state on supported Linux/macOS/Windows routes, tiny native
  compile/run witnesses and repeated setup. Receipts identify source, input
  hashes, requested artifacts, observed versions/origins and cost. Changed
  provisioning inputs require affected revalidation; outage evidence is not a
  pass and cannot waive the existing publication graph. Generated release jobs
  use the shared exact provisioning action before their first tool use, not
  rolling Rustup or cargo-dist installer scripts.
- Trace the Linux x86-64 musl archive from the cargo-dist build through
  download, checksum and extraction to
  [verify-release-binary](../../../ci/README.md#verify-an-unpacked-release-binary).
  Verify that the tested CI compiler and the actual archive executable reach
  the comparison before hosting. Match the release tag, source and build
  revisions, platform, digests, versions, features, output and timing.
  With `node ci/infra/release-workflow-selftest.cjs`, exercise a bad archive,
  missing success output and failed command behind a logging pipeline.
  Reject drift in the archive target's resolved features and missing or
  duplicate compiler packages even when the native host graph is correct.
  Check that a skipped comparison or missing witness prevents the reusable
  workflow from asserting readiness. The preparation evidence must stay
  outside the host job's release-asset pattern.
- For release-workflow changes, including repairs and cleanup, verify the
  `publish-release` independent-review gate: a non-author reviewer examined the
  actual candidate, findings were resolved, and later changes received affected-
  delta review. Automated checks and author self-review alone are insufficient;
  missing evidence is a finding, not inferred clearance from a successful run.
- Trace the non-publishing credential preflight from its manual and
  release callers to the actual `publish` environment. Only canonical trusted
  refs select that environment; PR execution never selects publisher secrets.
  Run the credential inventory guard and offline selftests. Added, removed or
  renamed publisher secrets must change the inventory, implemented verifier
  and actual workflow mapping together; compare targets with publishing
  manifests. Verify secret scope and forwarding at every reusable-call edge;
  selecting an environment does not forward repository secrets. Include a
  missing-forwarding negative control, not only an inventory of secret names.
  Treat ephemeral `GITHUB_TOKEN` separately through least-privileged
  workflow permissions. A token-presence check, public API response or package
  dry-run is not authentication; preserve the checker's stated scope limits,
  invalid-token negative control and failure-vs-outage distinction.
  Verify complete generated workflow freshness through `release-workflow.cjs`,
  not a partial changed-line comparison. Failed, cancelled and skipped preflight
  must block hosting despite the generated host's `always()` condition.
- Compare checked [host-language backends](https://github.com/jdevuyst/kio/issues/4)
  with the latest published compiler’s host targets. An accepted backend on
  an unreleased branch stays unchecked. Trace the handoff from
  [backend acceptance](../add-backend/SKILL.md#acceptance-and-reporting)
  to [release verification](../publish-release/SKILL.md#publish-and-verify).
  If the live issue is unavailable, report the comparison as unverified.
- Locate the first irreversible publication, including immutable GitHub release
  assets, and verify that it is explicitly identified as the point of no return.
  Trace actual `needs` edges and conditions through generated/reusable workflows:
  binary builds, package checks, inspected VSIX, candidate-image native acceptance
  and promotion, and website build/smoke must succeed before that boundary.
  Registry publication follows successful binary hosting, and Pages deploys the
  prepared website artifact. Merely gating registries does not protect earlier
  publication. Failure/cancellation/skip controls must cover every prerequisite
  and require actual execution witnesses where `always()` could bypass skips.
  Keep external prerequisites, such as exact-source CI and human approval,
  explicit in `publish-release` when the graph does not enforce them.
- The image and editor registries consume one authenticated VSIX artifact ID
  and hash from the same source. Acceptance uses the built immutable image
  digest, and promotion reuses that digest without rebuilding. Both platform
  manifests carry truthful source/payload provenance; native execution evidence
  establishes only the platform actually exercised.
- Monthly/manual publication shares the same acceptance path. Failed
  candidates never replace `latest`. Shared publication concurrency and
  source-ancestry checks prevent an older candidate replacing a proven newer
  image; a successfully accepted release may publish its source-specific tag
  while retaining newer `latest`, recording both identities.
- Native acceptance retains its real installed-editor/lifecycle/refresh and
  negative controls; missing prerequisites fail rather than silently reduce
  the test. Hosted-runner preparation must preserve the candidate's identity
  and avoid local/self-hosted destructive cleanup. Evidence uploads use a
  reviewed allowlist, not an entire checkout, profile, credential directory or
  runtime state tree.
- Reusable-workflow permission ceilings admit required package operations;
  individual jobs retain least privilege. Check canonical-repository/tag/plan
  guards, environment ref policies and secret forwarding. Release-tag website
  deployment needs an environment that admits those tags; workflow permissions
  alone do not establish readiness. Recovery guidance targets the actual
  failed registry leaf, preserving successful siblings, packages and candidate
  evidence after partial immutable publication.
- Verify pre-boundary rollback is supported by receipts written before tag
  mutation: prior digest/absence, candidate identity and a guard against replacing
  subsequent publication. Check cancellation authority and reconcile actual
  channel state after the jobs drain. Post-boundary recovery must not rewrite frozen source/tags or
  rebuild payloads merely to retry a publisher. Cleanup preserves required
  artifacts and useful local evidence, targets only authorized attempt resources,
  and does not claim to erase provider-internal audit trails. Keep these rules
  coherent across workflows, release instructions and channel documentation.
- Walk the release, commit-preparation and push instructions through two repairs
  after a candidate reaches `main`: a mistake in the version commit and a faulty
  test introduced earlier in the candidate. Both should lead to the same
  [repair policy](../publish-release/SKILL.md#repairing-an-unreleased-candidate).
  Check that the selected range starts at the defect, any recommendation for a
  follow-up identifies its reason, the replacement SHA gets its own validation,
  and cleanup accounts for superseded runs without losing publication evidence.
  Contrast a narrow setup fix with a change to shared compiler behavior.
  Check that local reruns follow the affected inputs, including any newly
  exposed gaps, while the exact-source hosted requirements still apply.
  Verify that a new SHA alone cannot trigger an all-case local run.
  Repeat the comparison after immutable publication: both paths must preserve
  the published source and its runs. Test the distinction between tags and branch
  history: a proposed `main` that drops a previous release commit must fail the
  ancestry check even if every release tag is intact.
- Exercise the [release history check](../prepare-commits/SKILL.md#check-release-history)
  with a local merge followed by a single-parent repair. Verify that
  preparation preserves the resolved tree when flattening the merge.
  Review, push and release must reject the unflattened range even if
  the remote already has the merge. Check a linear candidate, a missing
  base and a candidate missing the previous release. A merge in the
  protected prefix stays untouched. Verify that a post-release correction
  adds a commit without offering to rewrite the release.
- Exercise the [published blog ancestry check](../prepare-commits/SKILL.md#preserve-published-blog-revisions)
  with a post's first deployment, a deployed edit and a later pushed edit
  awaiting deployment. Include a superseded successful deployment. Check that
  a rewrite dropping either published revision's original commit fails even
  with identical final contents and a recovery ref. Verify that an ordinary
  authorized rewrite can regroup the undeployed edit, and that unavailable
  deployment evidence protects the affected edits on GitHub `main`.
- Exercise pre-publication cleanup with a superseded SHA, a new dispatch on
  the same SHA, and a successful retry within the original run. Verify that
  only fully superseded separate runs qualify for deletion. A partial replacement
  can leave the old run as the sole evidence for another platform.
- Check the point-of-no-return guidance against a partially published release.
  Can the user tell which artifacts are already public and decide whether to
  interrupt the remaining uploads?
- Recovery reports identify the publication boundary already crossed and the
  remaining reversible actions, and whether existing artifacts can finish through
  `Resume release` or a new version is required. Every run that performed an
  irreversible publication retains its logs and exact automation commit in
  history, even when a later step failed; further repairs use a new commit.
  Successful recovery runs are retained too. Temporary code is removed by a
  follow-up commit, not by rewriting away publication provenance. Cleanup
  classifies actual channel effects, not only the overall run conclusion.

- Exercise [post-release cleanup](../publish-release/SKILL.md#reclaim-local-disk-space-after-publication)
  with a verified release, a partial publication and a pending consumer
  of a local build. Check that verification precedes closeout, required
  evidence and inputs survive, and cleanup can resume without publishing
  again. Check measured recovery and retained resources on each host.

## 6. Linter configs

Check that `repo-lint/markdown-lint` uses `.markdownlint.json` and that
`repo-lint/github-lint` runs `ryl check` offline with `.ryl.toml` over the
whole `.github` tree. Verify that a duplicate key fails and that Actions
triggers using `on` pass. Check the inventory in `ai/topics/repo-layout.md`.

## How to report

Group findings into:

1. **Broken references** — workflow → missing script, CODEOWNERS → missing path.
2. **Bucket organization** — scripts in the wrong bucket or at the wrong level.
3. **Template / CONTRIBUTING drift** — templates that don't match the documented workflow.
4. **Undocumented workflows** — workflows present but not named in ai/topics/repo-layout.md.
5. **Workflow security** — a `pull_request_target` workflow with an over-broad `permissions:` scope, a missing `contrib case` / confinement gate on `contrib-run.yml`, or a sanction-rule mismatch between `pr-policy-check.yml` and `pr-auto-close.yml` that mis-closes valid PRs or keeps unsanctioned ones open.

For each finding, cite the file and the missing/extra reference.

**Default: report only.** If invoked with a fix-it directive, follow [`ai/topics/audit-fix-mode.md`](../../topics/audit-fix-mode.md).
