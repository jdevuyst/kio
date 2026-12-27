---
name: review-commits
description: Review recent commits for behavioral authority, hygiene, pairing, portability, proportionality, partial work, and useful follow-up audits
allowed-tools: Read, Grep, Glob, Bash, Skill
---

# Review commits

Walk a recent slice of commits as a narrative pass: what landed, how it landed, what's missing, what's notable. Different from the snapshot-shaped `audit-*` skills — those ask "is the current state consistent?" This asks "is this slice of work in good shape?"

## Window selection

- **Default**: unpushed commits on the current branch (`git log @{u}..HEAD`). If the branch has no upstream, fall back to commits not present on `main` (`git log main..HEAD`); if on `main` itself with no upstream, fall back to the last seven days and say so in the report.
- **Explicit window**: if the user names a time range ("this week", "since Monday", "the last three days", "since v0.2"), translate it to a `git log` argument and use that instead. Take the user's words as authoritative — don't second-guess by also showing the default.

Name the window in the report's headline so the reader knows what slice was reviewed.

Determine a diff base separately from the authority baseline: use the left endpoint of an explicit revision range, the branch merge base for the default branch range, or the parent of the oldest selected commit for a time window. A selected review window never resets contract authority.

## 1. Collect the window's commits

```
git log <window> --pretty=format:"%h %ad %an %s" --date=short
git log <window> --stat
```

Cluster the commits by coherent outcome, using area and dependencies to guide inspection. Read messages and diffs needed for the requested review. For history-only preparation, reuse authenticated prior authority/review/test receipts and inspect the mapping, final tree identity, attribution, boundaries and any resolutions; do not automatically repeat a semantic audit of every original checkpoint. New source changes or unresolved authority still require the full applicable review below.

## 2. Commit hygiene

For publication review, run the [release history check](../prepare-commits/SKILL.md#check-release-history)
on the whole candidate, even when reviewing a smaller repair. Block any
merge in the outgoing history or loss of a published ancestor. During
development review, account for both parents and conflict resolutions
when planning consolidation. Local merges are allowed.

For each commit in the window:

- **Authorship** — Check the Git author and co-author trailers against the people and agent types that authored the change. For consolidated work, compare each commit with the attribution in its approved group and archived inputs, grouping model variants under their agent type. Verify that the final outgoing commits still carry those credits after signing.
- **DCO sign-off** — unsigned commits are normal on unpushed/local work; sign-off is added only when the user asks, immediately before a push (AGENTS.md § Universal rules — Commits, sign-off, and push). Don't flag a missing `Signed-off-by:` as a hygiene defect — just report whether the window is fully signed, since it must be before it can be pushed.
- **Message accuracy** — does the message accurately describe the diff? Watch for overclaim ("fix issue #X" when only one of X's sub-cases is handled), generic verbs that hide content ("update", "tweak"), and missing scope prefixes if the repo uses them.
- **Granularity** — prefer far fewer large coherent publication commits. Each major new feature or major change needs its own standalone publication commit; new backends always qualify. Include its related fixes/refactors and paired specs/docs/tests/migrations, not unrelated work or separate major outcomes. Judge significance by meaning, not diff size or checkpoint count. Other related changes may share a coherent commit; shared prerequisites may occupy earlier commits. Local checkpoints are allowed, but prepare them before publication with [`prepare-commits`](../prepare-commits/SKILL.md), never an unapproved rewrite.
- **Messages** — concise subjects name salient features, breaks, fixes, optimizations or refactors; bodies retain necessary technical impact/rationale/validation, not every checkpoint. No session links or private context. Neighboring verbose history is not authority to repeat it. Required public metadata trailers and author attribution remain intact.

## 3. Behavioral-contract authority

Verify each blog post occupies its own publication commit, with only directly
related assets or harnesses. Other posts and unrelated changes belong separately.

For rewritten history, apply the [published blog ancestry check](../prepare-commits/SKILL.md#preserve-published-blog-revisions)
even when the final post text is identical. Verify the original commits that
supplied deployed revisions against the proposed tip.

For publication commits introducing or changing blog posts, verify that
[`review-blog-post`](../review-blog-post/SKILL.md) succeeded on the final post
contents before DCO sign-off.
Check the review's content identity, compiler context and unresolved objective
findings; do not infer review from a trailer or green site build. Missing review
evidence blocks new sign-off/publication, not unrelated commits. Optional
editorial suggestions may remain declined.
The final-content review includes all links and published-release correspondence
for ordinary repository file/directory links. A valid hash or local tag alone
does not establish that verification.

For changes to an existing post, compare its prior published contents with the
final revision and inspect intervening diffs where needed. Apply
[`docs.md` § Blog posts](../../topics/docs.md#blog-posts): only routine
spelling/grammar/formatting corrections preserving meaning and the post's account
of Kio may remain unannounced. Check meaningful changes, including terminology
updates and revisions for newer Kio versions, for the owner's dated, italic
`Edit:` notice. Small code/API updates preserving an example's purpose do not
waive it; formatting-subject edits can also be substantive.
Check consolidated notices against actual publication boundaries: related
unpublished changes may share a succinct notice, while published revisions
must retain accurate timing and material corrections. Signing and Kio release
dates do not establish when a website revision became public.
Check exact-text approval
for post, harness and notice changes from the available authority record;
neither a small diff nor an added notice grants editing authority. Report
unavailable history or approval evidence explicitly. Route broader historical
communication concerns to `audit-blog-history`.

This is the commit-range check for AGENTS.md § Universal rules — "Behavioral contracts cannot be rewritten retroactively."

For every normative behavior delta in the window, record:

- the exact behavior that changed;
- its authority under the effective authorized contract: the relevant specification at the start of the user-requested unit of work plus any specific user-authored instruction or approval given before implementation that deliberately superseded or settled it; and
- which nearby artifacts are supporting evidence rather than authority.

For a breaking change, verify that concrete before/after impact on programs,
behavior and public host/tool consumers, plus alternatives, was presented for
explicit user approval before implementation. A cleanup label or green migrated
corpus does not establish that approval.

Inspect the baseline contract with `git show <authority-base>:specs/<file>`; do not judge authority from the final tree alone. Start from the diff base, then use `git log` and `git blame` on changed normative lines to find precursor spec edits belonging to the same user-requested work; extend the authority review behind the selected window and move `<authority-base>` to the parent of the earliest such edit. A commit, branch, session, delegation, or spec-only precursor does not reset the baseline. A delegated task must cite authority traceable to the user or baseline contract; its own wording is not authority. If the review has no access to that authority record, mark the delta **unverified** and blocking until the user confirms it, rather than inferring authority from the diff.

Flag a normative spec change without prior authority and a workaround that introduces a new cross-phase capability, metadata channel, cache contract, or accepted program. A specific user instruction given before implementation may supersede the baseline specification; absent that instruction, selecting between multiple contract-compatible normative behaviors is a finding. If a later user decision approves the behavior, record the original delta as unauthorized and treat the retained implementation as a proposal requiring a fresh review against the new effective contract; the later approval does not retroactively clear the process violation or waive any pairing, test, or review gate. Editorial spec clarifications and implementation details the contract leaves incidental, unspecified, or evolving do not need separate authority.

Before treating an existing encoding, artifact shape, internal version tag, or
draft protocol as compatibility authority, establish whether it was actually
released or explicitly promised stable. Migration code, compatibility framing,
legacy read/write paths, and format-version bumps require that real compatibility
obligation; an unreleased implementation experiment does not acquire one merely
because it already carries a version label.

Review findings under AGENTS.md § Universal rules — “Account for findings.” Check the user's task and session instructions for repair scope, including read-only limits. Do not flag a clear, bounded repair solely because the defect predates the task. Verify that each material finding was repaired, placed in an authorized tracker, or explicitly reported with its unresolved disposition; flag silently dropped findings and substantial unrelated work without authority. Keep behavioral-contract, protected-content, tracking and publication approvals distinct from ordinary repair scope.

### Rust compiler library compatibility

For a change to `kio_lang::api` or a type or operation reachable through its
public signatures, compare the crate's [API stability policy](../../../kio-rs/src/lib.rs)
at the authority baseline and the candidate. Confirm the specific authority
for any compatibility break. Use the supported import path in the external
client check and review the crate-root example and listing for current
availability. This policy concerns the compiler crate. Its generated Rust host
API is reviewed under the separate backend rules below.

When backend code omits or replaces an operation or relies on a host
assumption, apply the [decision rule](../../topics/emit.md#new-assumptions-about-a-host)
even if public declarations are identical. Trace any lost capture or check
to a prior decision covering that consequence. Verify that the independent
client and controls would detect the specific failure.

### Host API stability transitions

For every host-backend API change, read the backend's status at the authority
baseline and classify the changed surface against
`specs/backends/README.md` § Host API stability. The protected surface includes
target/configuration keys, public output and loading entry points, namespaces
and handles, exposed names and types, call stages, documented FFI
representations and runtime interaction, and the documented host-language or
runtime floor. Do not treat private helpers, cached generated artifacts,
unspecified layout, or an intentional `kio sig` package-contract change as a
backend API break.

- A compatibility break while the backend is `stable` is blocking. An
  explicitly approved demotion must already have been published before the
  break; approval of the break alone does not override `stable`.
- A compatibility break while the backend is `evolving` still needs explicit
  user approval for that concrete break. The value is not standing authority.
- Promotion and demotion each need explicit prior user approval, matching spec
  and host-guide fields, and the exact commit footer trailer
  `Host-API-Stability-Transition: <backend> <old> -> <new>`. Promotion fixes the
  then-documented API as the non-retroactive compatibility floor. A shared
  emitter/runtime change must satisfy every `stable` backend it reaches or use
  a compatibility-preserving split.
- A backend spec/guide rename is removal of the old ID plus addition of the new
  ID, regardless of Git's similarity result. The old status does not transfer:
  a stable ID needs an earlier published demotion, and the new ID starts
  `evolving` with its field present in the addition commit.
- On a merge, a matching policy-bearing parent can supply an already-validated
  state. A weakening or removal cannot inherit from a stale branch that
  predates the stable state; a state made only by merge resolution is new in
  that merge and needs the same transition or removal proof.

The repository lint proves the mechanical field/default/mirror/trailer facts;
the review proves authority from the user-interaction record. Status never
supplies evidence of quality, correctness, completeness, or conformance.

For compiler changes, enforce AGENTS.md § Universal rules — "User declarations
never become compiler primitives by name." Inspect new or modified semantic
branches in parsing/desugaring, typing/substitution, recursive lowering,
structural recovery including `route`, capability annotation,
evaluation/optimization, and backends for hard-coded user-spellable names,
constants naming shipped Kio libraries, comparisons against compiler-hard-coded
or otherwise distinguished ordinary-library identities, and raw source argument
indices used as a remembered library ABI. Block any typing, lowering,
tail-position, evaluation, visibility, capability, or argument-selection
behavior selected that way. Replacing a bare name with a hard-coded fully
qualified library identity is not a repair. Generic use of the identity selected
by the resolved program remains legitimate for exact capture/visibility-edge
validation, nominal equality, ordinary dispatch, host linking/backend naming,
diagnostics, and caching. Require general structural semantics or an explicitly
authorized language construct, plus a same-spelling unrelated negative control,
a differently named or rehomed structural positive control (or a renamed
declaration carrying the authorized explicit capability), and every applicable
qualified/selective and prefix/UFCS route.

### Complexity checkpoint

For a compiler-design or repository-automation delta, also inspect the observable half of AGENTS.md § Universal rules — "Disproportionate machinery is a design-stop signal" — together with [`ai/topics/implementation.md`](../../topics/implementation.md) § Complexity checkpoint for compiler design or [`ai/topics/local-tools.md`](../../topics/local-tools.md) § Script portability, as applicable. When the reviewed change adds or materially expands machinery for one narrow behavior, and that machinery plausibly appears disproportionate to the contract, name the lasting special state, dedicated code branch or execution path, and cross-phase or cross-consumer machinery it adds or expands. Compare that shape with simpler representations or contract-compatible designs, including an existing external supervisor for lifecycle automation, and check cache and performance consequences plus deletion and consolidation opportunities. Do not use line, file, or touched-phase counts as a threshold: a small diff can add a lasting exception, while a large diff can remove states or paths. Routine maintenance that merely preserves pre-existing state or paths does not trigger this checkpoint and is not made unverified by a missing historical interaction record.

For a change that meets that trigger, inspect the available user-interaction and delegation record for evidence that the checkpoint occurred before the reviewed change expanded the machinery and, when the contract was ambiguous, that the selected design was authorized. If that record is absent or does not establish the checkpoint, mark the process half **unverified**; do not infer it from a polished final diff. Report separately whether the observable implementation is justified by the effective contract and remains within authorized scope.

## 4. Pairing discipline

For changes touching signature replay, host descriptors, retained facade
planning, or deprecated emission, review the complete retained closure for the
four coupled properties: emitted history-only declarations are visibly
deprecated, optional for current hosts (including type selection), inert in
live loader/runtime/package paths, and live-dominant when provenance overlaps.
Check incompatible same-identity declaration epochs explicitly: live wins, and
affected retained roots and dependencies are omitted rather than merged,
widened, or selected by replay order. Where a target cannot satisfy the four
properties, require omission plus the documented source-compatibility caveat
rather than a dead host obligation.

AGENTS.md ties many implementation changes to specific spec / docs / tooling updates. For each cluster in the window, check the matching update happened:

- **Parser / lexer** (`kio-rs/src/pass/parser/`, `kio-rs/src/pass/lexer.rs`) ↔ `specs/grammar.md`.
- **Typer** (`kio-rs/src/pass/typecheck_core/`, `kio-rs/src/pass/typecheck_full.rs`, `kio-rs/src/prime/`) ↔ `specs/language.md` / `specs/prime.md`.
- **Formatter** (`kio-rs/src/cmd/fmt.rs`, `kio-rs/src/kiodoc/fmt.rs`, `kio-rs/src/lsp/formatting.rs`) ↔ `specs/style.md`.
- **CLI** (`kio-rs/src/main.rs`, `kio-rs/src/cmd/`, `kio-rs/src/bin/kio-prime.rs`) ↔ `specs/cli.md` (excluding internal debug flags, which should carry the no-impl-in-spec comment).
- **Exit codes** (any `process::exit` change) ↔ `specs/exit-codes.md`.
- **Backends** (`kio-rs/src/backends/<lang>*`) ↔ `specs/backends/<lang>.md`.
- **Added, changed or removed `target` options** ↔ the same commit's
  [backend authoring guidance](../../topics/emit.md#target-options). For a
  new option, check which other hosts would benefit and how a new backend
  author would recognize and test it.
- **Package files** (`kio-rs/src/package*`) ↔ `specs/package.md`.
- **New manifest** (any `Cargo.toml`/`package.json`/etc. added) ↔ `ci/src/checks/repo/manifests.rs` mirror inventory.
- **New `.github/workflows/*.yml`** ↔ ai/topics/repo-layout.md naming.
- **New `specs/backends/*.md`** ↔ ai/topics/specs.md.
- **New `specs/backends/*.md`** ↔ matching `docs/hosts/*.md` with equal `Host
  API stability: evolving` fields.
- **Host API stability transition** ↔ matching spec/guide values, the exact
  transition footer trailer, prior user approval, and no forbidden break in the same
  change.
- **`specs/` change** ↔ `docs/` page that teaches it (per ai/topics/docs.md, "`docs/` may lag in coverage but never in correctness").
- **New language feature** ↔ golden in `test-data/goldens/` (and per `TESTING.md`, possibly generative).
- **Changed guarantee, algorithm or proof premise** ↔ check its [proof obligations](../../topics/specs.md#proof-obligations). Follow a changed dependency to the claims that rely on it, including when the proof files themselves are untouched.
- **Repository automation** ↔ applicable-platform classification and evidence per `local-tools.md` § Script portability; a changed shared path must not deepen a known OS-specific dependency.

For each commit cluster, list the *expected* pairings and the *observed* ones. Mismatches are the primary finding.

For Markdown prose, apply the [audience check](../../topics/audience.md#check-for-a-change-of-reader).
Read the changed passage with its surroundings. Flag a switch to a different
reader's task even if every statement is true. Check root document changes
and renamed paths against the [audience map](../../topics/audience.md).

For changes affecting Kiodoc Markdown examples, apply the
[Kiodoc example review](../../topics/docs.md#reviewing-kiodoc-markdown). Check the evidence
for the visible instructions and Kiodoc annotations against observed
behavior, including any setup supplied by the reviewer. Verify exit codes
against the relevant process. A passing documentation check alone cannot
confirm runtime behavior.

### Instruction and audit coherence

For each change cluster, assess whether authoring guidance, workflow skills,
automated checks or audit procedures rely on rules or assumptions it changes.
An unchanged public contract does not imply unchanged audit assumptions.
Identify the owning guidance and affected consumers; briefly explain whether
they were updated, already sufficient or inapplicable. Use the existing review,
not a new registry, mandatory matrix or blanket instruction-editing requirement.

For CI changes, follow [CI development](../../topics/ci-development.md).
Check the affected [CI design principles](../audit-design/SKILL.md#4-ci-design)
and verify approval for changes or departures.
Check that an agent starting from the task can find the feature and
verify its effects, including automatic behavior without a new flag.

For changes to skills or other agent guidance, apply [cleanup registration](../../topics/cleanup.md#registration)
to the effects of following the instructions, including calls to unchanged
tools. For code or guidance that changes storage, check the cleanup
index, exemptions, owner commands, `free-disk-space` and audit probes
together. Include renamed and retired outputs and interrupted runs.

Keep each norm in one authoritative home: public behavior in its specification,
universal agent gates in `AGENTS.md`, domain guidance in its topic or workflow,
and test strategy in `TESTING.md` or the corpus contract. Brief discovery
summaries and audience-specific explanations remain useful; link to the owner
rather than maintaining competing requirements or duplicated mechanics.
Change `AGENTS.md` only when its universal rules or discovery routes change.

For central reader-facing concept changes, apply
[`docs.md` § Terminology](../../topics/docs.md#terminology): record a glossary
update, existing coverage, or why no entry is useful. Check meaningful omissions
and unnecessary growth as well as accuracy; linked teaching prose does not
replace the vocabulary reference or the specification's behavioral authority.

Audit skills retain independent, concrete checks against those owners, including
counterexamples and evidence limits; a pointer or assurance that the authoring
workflow was followed is not a substitute. Assess this impact as part of the
original change, but update files only within its authority: report-only review,
protected-text approval and unrelated-finding boundaries still apply.

### Corpus and expected-output changes

Apply [`TESTING.md` § Corpus and expected-output maintenance](../../../TESTING.md#corpus-and-expected-output-maintenance)
to changed case source, annotations, assertions and expectations. Check what the
old case exercised before accepting the replacement: a migration must not hide
an unapproved break or remove focused coverage of a still-supported form.
For an approved break, verify that its migration stays within the approved scope.
For incidental human-readable `stderr` edits, compare category, meaning and
useful information rather than requiring approval for changed words or layout;
an unchanged exit code alone is insufficient. Explicitly contracted output and
machine-readable formats remain protected. Apply this check to small edits too,
not only bulk rewrites.

### Bulk corpus migration evidence

For broad source rewrites, apply the classification and evidence requirements
in [`ai/topics/local-ci.md`](../../topics/local-ci.md) § Proof-carrying bulk
corpus migrations. Changed-file ownership is not behavioral classification.
Verify the canonical-owner map, transformation-appropriate equivalence evidence,
preserved case contracts and explicit treatment of uncertain rows. Classify
actual compiler interactions per slice; neither a shared batch nor unchanged
expected output alone establishes the answer. Syntax/formatter-subject changes
remain behavioral; ordinary adopters may be mechanical migrations.

Check that genuine new/behavioral goldens have exact full-matrix, all-case
evidence, and migrations have bounded risk representatives plus normal harness
coverage. Apply the owning policy's risk-based sampling rules, including for
dynamic Prime; do not manufacture a full-leaf obligation from touched-file
counts. Reuse valid results and scope invalidation to what later changes affect.
Missing classification evidence or an unrepresented interaction is a finding
requiring diagnosis, not automatic full-matrix coverage of the inventory.

Review the aggregate case × implementation × phase scope across commands.
Effectively corpus-wide full-matrix work needs the policy's explicit user
direction and risk argument even when written as exact lists or split runs.
Flag disproportionate coverage plans as well as insufficient coverage; an
agent-authored plan is not authority to enlarge the gate.

## 5. Partial implementations introduced

Look at the diff for the window:

- New `TODO` / `FIXME` / `XXX` / `for now` / "residual" / "stays as" comments added by the slice's commits. (See `audit-partial-implementations` for the full phrase list.)
- Commit messages claiming "fix issue #X" — verify the full issue is handled, not just a slice. If incremental, the commit message should say so.
- New `unreachable!` / "not supported" arms without a spec rule backing them.

## 6. Issue scope and authority

Apply the [proposal review](../implement-issue/SKILL.md#proposal-review) to each issue associated with the requested changes, including partial work and issues identified outside commit messages. Read the live discussion and private notes. Check implementation and validation before treating the work as complete. Publication of a proposal alone establishes no authority to implement a disputed contract.

For issue-backed commits, verify the number, contribution or completion status, and retention through consolidation against the original groups and net released changes. Flag premature closing keywords. See [issue trailers](../implement-issue/SKILL.md#commit-references).

## 7. Scope / velocity smells

- Files touched many times by independent commits — could indicate insufficient planning or branch-management friction.
- Commits that look like rebase residue (empty bodies, repeated subjects, very small diffs in unrelated files).
- (When reviewing a time-window rather than unpushed work: branches present locally but unpushed for longer than the window — surface for triage rather than judgment.)

## 8. Smart routing to audits

If the window's commits touched specific areas, suggest running the matching audit skill *after* the review:

- Touched name resolution or feature design? → `audit-open-world`.
- Touched the front-end pipeline or Prime AST? → `audit-surface-forms-survival`.
- Added `*.kio` corpus or docs snippets? → `audit-surface-forms-usage`.
- Touched specs without docs/, or vice versa? → `audit-spec-drift`, `audit-docs-drift`.
- Touched `.github/` or `ci/`? → `audit-github`.
- Bumped versions or added a manifest? → `audit-versioning`.
- Touched `specs/backends/*`? → `audit-backends-shape`.
- Added tests or features without tests? → `audit-test-strategy`.

Don't run them automatically — recommend them in the report so the user can choose.

## 9. Working-tree context

Surface (don't act on):

- Uncommitted changes (`git status`).
- Local branches with commits not present on `main` (when reviewing a time-window — for the default unpushed scope, this is what was already reviewed).

This is context for the user, not findings — they may be in-progress on purpose.

## How to report

Structure the report as a narrative, not a flat list. Suggested shape:

1. **Headline** — one sentence: which window was reviewed, how many commits, what areas, anything striking.
2. **What landed** — bulleted summary of the clusters with a line each.
3. **Hygiene** — sign-off status, message accuracy, granularity issues.
4. **Contract-authority and scope ledger** — each normative behavior delta and its authority, any unverified/unauthorized blocker, and each material finding’s disposition or unresolved scope decision.
5. **Pairing gaps** — implementation that landed without its expected spec / docs / test / version-mirror counterpart.
6. **Partial work introduced** — TODOs, carve-outs, overclaimed fixes.
7. **Issue scope and authority** — changes that exceed an accepted proposal or misstate its completion.
8. **Recommended follow-up audits** — which `audit-*` skills are worth running now.
9. **Working-tree context** — what else is in flight locally.

Cite commits by short hash + subject.

**Default: report only.** If invoked with a fix-it directive, follow [`ai/topics/audit-fix-mode.md`](../../topics/audit-fix-mode.md) — apply fixes for the pairing gaps and partial-work findings, then produce the report.
