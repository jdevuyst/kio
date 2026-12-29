---
name: audit-docs-drift
description: Audit docs/ for contract drift, missing coverage, a broken standalone learning path, and inconsistent linked-document structure
allowed-tools: Read, Grep, Glob, Bash
---

# Documentation audit

This skill checks the two governing promises in `ai/topics/docs.md`: "`docs/` may lag in *coverage* but never in *correctness*" and "`docs/` is a standalone introduction to Kio."

`specs/` and the implementation are the source of truth. `docs/` is derivative. If they diverge, `docs/` is the bug.

Read ai/topics/docs.md before starting. Apply the [audience check](../../topics/audience.md#people-using-kio)
to each page in scope. Identify the reader's task and assumed knowledge.
Flag passages that require unexplained compiler knowledge or switch from
using the feature to maintaining its implementation, examples or audits.
Check the passage in context, including what a reader arriving directly
from a search result can see.

## 1. Per-doc spec anchors

For each file under `docs/` (`tutorials/`, `guides/`, `hosts/`):

- Identify which spec section(s) the doc is teaching.
- Read both side by side. Flag any factual claim in the doc that the spec contradicts or doesn't support.
- Pay particular attention to syntax, semantics of macros, type-system rules, package structure, and host-integration details — these are where drift bites hardest.
- For each `docs/hosts/<lang>.md`, compare its publication header with
  `specs/backends/<lang>.md`: both must carry exactly one equal `Host API
  stability: evolving|stable` field immediately below the title, followed by
  an adjacent link to the shared contract. Neither may assign the backend a
  version, maturity tier, or other stability label, and any concrete
  known-caveat banner must appear in both with the same breakage and host
  action. Run `kio-ci test run repo-lint/backend-api-stability` for exact
  values, complete backend/guide coverage, the new-backend `evolving` default,
  rename semantics, timely field introduction, and transition records.

## 2. Kiodoc snippets

`docs/` snippets use Kiodoc (GitHub-flavored Markdown + fence attributes for runnable / validatable Kio snippets). The default expectation is that docs snippets are checked by `kio doc check`; `{ignore}` is a last resort, not a convenience flag.

- Apply the [Kiodoc example review](../../topics/docs.md#reviewing-kiodoc-markdown) to every
  example in `docs/**/*.md`, including blog posts, or to each document
  selected for a focused audit. Follow the visible steps and reconstruct
  what Kiodoc actually checks. Verify both against observed behavior.
  Check a declared exit code against the actual process even when the
  prose omits it and `kio doc check` passes.
- Check that essential setup is visible or directly linked. Allow incidental
  harness scaffolding and clearly identified fragments. Report missing
  prerequisites, discrepancies and limits on reproduction. Preserve the
  [blog rules](../../topics/docs.md#blog-posts) for protected posts.
- For each page, compare its first use of each library with the imports in
  hidden harnesses, file fences and the package's `support` roots. Follow the
  link a reader sees. A catalogue below the setup steps cannot supply them.
  In a fresh consumer outside the documentation tree, use the visible
  dependency declaration, run `kio dep fetch` from the stated directory and
  check the shown import and an actual use. Include required host bindings.
  Reuse a verified setup across pages only when the source, local name and
  bindings agree. Exercise each distinct import. For excerpts from a library
  itself, check that the page distinguishes that context from consumer code.
  Record the page, first use, steps and result, including any untested paths.
  Where network access is unavailable, verify a local source separately and
  identify the Git steps that remain unchecked.
- If a required tool is unavailable, inspect the examples against the spec and implementation and identify the checks that remain unverified.
- Count every `kio {ignore}` fence. For each ignored snippet, decide whether a Kiodoc feature could validate it: hidden/visible harnesses, document-scoped `{file}` fences plus a file-backed harness for multi-file context, `variant=KIND`, `check_exit_code=N`, or `placeholder={"...":"valid_replacement()"}` for display-only placeholders.
- Flag any ignored snippet that appears compilable, or that uses placeholder text such as `...` without a `placeholder=JSON_OBJECT` substitution when a valid replacement is apparent.
- Accept `{ignore}` only for true syntax/type fragments or examples that still cannot be made meaningful under Kiodoc. `variant=KIND ignore` is acceptable for skipped file-kind fragments.

## 3. Recently-changed specs vs docs

Run `git log --since="3 months ago" --full-diff --stat -- specs/` and find commits that changed spec content. For each:

- Identify the docs pages that teach the affected spec section.
- Check whether those docs pages were updated in the same commit or in a follow-up.
- If not, flag the page as a drift candidate.

## 4. Removed / renamed features

Grep `docs/` for symbol names, keywords, syntax forms, or macro names. Cross-check each against `specs/`. Anything in docs that no longer appears in the spec is either:

- A teaching-purposes naming choice (fine if explained).
- A stale reference to a removed/renamed feature (flag).

Particular suspects to grep: any keyword or intrinsic name; every macro name in the current palette — take the enumeration (both the spine and the algebraic families) from [`ai/topics/surface-forms.md`](../../topics/surface-forms.md) rather than hardcoding a list here; any `if` / `else` / `.stem.` / `lit` / `type` / `op` / `op_macro` / `op_var` / `equiv` usage.

## 5. Standalone learning path

Start at `docs/README.md` and follow the order and branches it recommends as a new Kio user would.

- Map each major language and ordinary-development concept to the first document that meaningfully explains it. “Major” means central to everyday Kio work, not every specification edge case or repeated host-specific detail.
- Flag central concepts that the documentation never teaches, concepts relied on before they are introduced, circular prerequisite chains, and unexplained terminology that prevents a reader from following the path.
- Flag any core explanation that requires the reader to consult specifications, source code, tests, blog history, agent guidance, or an external source. Links to those sources may add precision, but cannot replace the learner-facing explanation.
- Check that `docs/README.md` routes readers through a sensible primary learning path and clearly separates reference, task-oriented, case-study, and host-integration branches.
- Apply `ai/topics/docs.md`'s "Write for human readers" rule: assess each
  page's purpose, explanations, terminology, and usable examples or workflow
  for its advertised audience. Flag notes to self, AI-to-AI handoffs,
  unexplained shorthand, and maintenance or implementation bookkeeping that
  leaves the reader without the explanation needed to understand or use the
  material. Preserve technical precision appropriate to advanced guides and
  case studies; terminology alone is not a finding when prerequisites or
  nearby explanations establish its meaning.
- Apply [People and programs](../../topics/docs.md#people-and-programs):
  flag prose such as a host learning a requirement from a guide when a developer
  must read and configure it. Retain genuine automated reads and checks;
  report the obscured actor or missing user step, not a verb alone.
- Check whether the first call-model explanation enables a reader to
  distinguish supplying a type, supplying one product and calling a returned
  function.
  Require visible examples of singleton brackets, omitted types, tuple versus
  successive value stages, residual functions and adjacent-stage UFCS. Follow
  that model into macros: the whole final prefix value and projected block
  values form one product for one function stage; earlier prefix groups stay
  separate. Flag examples or prose that quietly
  restore flat curry crossing; passing fragments alone do not teach the rule.
- Audit tutorials as a sequence. Audit each guide as a standalone topic: it must either explain its prerequisites or link to where the learning path teaches them. Treat case studies and host guides according to the specialized audiences in `ai/topics/docs.md`.
- For host guides, check the early structured-data example and practical explanations of specialized APIs against `ai/topics/docs.md`. A list of wrapper or descriptor names without a usable value-construction and retrieval example does not satisfy that guidance.
- For each tutorial, identify its learner goal, prerequisites, and progression.
  Check consecutive `## Chapter N — Title` headings starting at 1, and whether
  each chapter advances that learning rather than inserting reference,
  migration, troubleshooting, or compiler-regression material. Judge category
  fit before proposing cosmetic heading changes.
- When relocating or consolidating material, preserve its useful lesson and
  audit the revised incoming links and reading order.
- Follow advertised reusable-library adoption routes. Apply the dependency-example and fetch/setup contract in `ai/topics/docs.md` § Keeping a case study paired with its POC; use [`audit-poc-docs-sync`](../audit-poc-docs-sync/SKILL.md) § Usable library adoption for the package-specific checks. A library description without a usable route to importing it is a standalone-workflow gap.

## 6. Internal link structure

Check the [cleanup guide](../../../docs/guides/pkg.md#removing-generated-files)
against a real generated directory for code and one for documentation.
Verify the notice warns about edits and extra files, names the appropriate
build and clean commands and points to an introduction useful without the
source package. Follow the [website audit](../audit-website/SKILL.md)
for local URL and heading checks.

Repeat the ordinary learning-path assessment using the original files exposed
by `kio manual`, without assuming a checkout or rendered website. Classify
unbundled links as essential authoring prerequisites or optional further
reading; report missing essentials and source-presentation obstacles. Compare
the portable agent guide and precise spec fallbacks with the teaching path:
ordinary language or idiom knowledge available only there is a docs-coverage
finding, even when nothing contradicts a specification. Inspect the bounded
external authoring trial separately; normal castle work permits precise spec
questions and integration-source inspection, which must not masquerade as
proof that docs sufficed. Bundle integrity belongs to `audit-bundled-docs`.

For every link from one document under `docs/` to another, compare any surrounding description and reading order with the destination itself.

- Flag descriptions or sequences that overstate or understate the destination's coverage, name the wrong audience or purpose, conceal a prerequisite, promise material the destination does not contain, or place the page before its prerequisites or after material that relies on it.
- Do not presume that either the description, sequence, or destination is the stale side. Classify the mismatch according to the truthful, coherent standalone learning path: the description may be wrong; the destination may be incomplete, misdirected, or misplaced; or the reading order may need to change.
- If resolving a mismatch would weaken or remove a meaningful description, identify the coverage or routing obligation it carried and verify that the revised docs still discharge it. Re-check the linking document's surrounding explanation, prerequisites, outgoing route, and place in the learning path; flag a newly hidden concept or broken transition as a coverage gap, not a successful wording cleanup.
- Judge each link structure by the documents' roles: catalogs and routing pages must direct readers accurately, sequences must preserve prerequisite order, and standalone pages must fulfill their advertised scope.
- A bare link whose destination is clear from context need not acquire redundant prose; this check is about the accuracy of descriptions that exist.

## 7. Linked-list consistency

Apply [Reachability from the root README](../../topics/readme.md#reachability-from-the-root-readme).
Check that the route goes through a page where a reader would look for the
topic. A cluster with incoming links only from its own members is orphaned.

## 8. Terminology coverage and precision

Apply [`docs.md` § Terminology](../../topics/docs.md#terminology). Start from
tutorials, guide explanations, README claims and CLI workflows, then ask which
Kio-specific distinctions a reader needs to find in `TERMINOLOGY.md`. Flag
omissions that leave a concrete confusion unresolved, even when a guide teaches
the subject; rows/records and library macros are useful omission controls.
Grouped entries and synonym routes count: do not require one entry per heading.
Then compare glossary entries with their current contract and teaching links,
and flag textbook material, duplication or peripheral implementation detail.
Correct existing entries and working links alone do not establish coverage.
Read the explanation without any formal aside. Can the reader tell what
to write and why it works? Check the same distinction in guides, examples
and generated documentation. Preserve the target language's own syntax.
Check explanations of macros, elaboration and normalization against the
terminology owner: macros construct checked code, elaboration translates the
surface, and the shared evaluator can execute prepared pure macro
implementations while elaboration is active. Flag false global sequencing
claims and descriptions of reflected source terms as computed runtime values.

## 9. Article series

Walk every directory immediately under `docs/` and look inside it for series,
including series grouped in subdirectories. For each series, find the written
conventions an author would use to add the next article. Flag a missing
convention even when the existing articles happen to look consistent.
Use [Article series](../../topics/docs.md#article-series) and the guidance
for the particular kind of page.

Compare the articles with those conventions and with each other. Check the
level of explanation, terminology and treatment of comparable examples as
well as the order in which readers find information. For a code
entry, check that someone arriving from `kio explain` can recognize the
condition and act on it. Evaluate indexes, reference tables and standalone
pages by their own purpose.

## How to report

Order findings by their effect on a reader's ability to understand and use Kio, not by the directory or document class in which they occur.

Group findings into:

1. **Docs contradict spec** — the most serious; user-visible incorrect information.
2. **Stale references** — names / features that have moved on.
3. **Drift candidates** — spec changes whose docs weren't updated.
4. **Broken examples** — missing steps or harnesses that change the example's
   meaning. Include actual results, output, diagnostics or exit codes that
   contradict the prose or annotations.
5. **Unjustified ignored snippets** — ignored Kio fences that should be validated with Kiodoc.
6. **Backend publication drift** — Host API stability field shape/value/parity,
   default, or transition-record failures; backend versions, maturity/ad hoc
   stability labels; or concrete caveats whose spec and host-guide banners do
   not match.
7. **Orphan pages** — docs not reachable from any index.
8. **Learning-path or standalone failures** — central coverage gaps, concepts used before introduction, circular prerequisites, missing routing, or explanations that require non-docs material.
9. **Link-structure mismatches** — a description, destination, or reading order disagrees about coverage, audience, purpose, or prerequisites; state which part should change and why, without presuming that any one side is authoritative.
10. **Terminology gaps or overgrowth** — a missing Kio-specific distinction,
    inaccurate explanation, competing definition, or unnecessary reference material.
11. **Missing or inconsistent series conventions** — name the series and the
    convention an author needs, or show where a reader loses their bearings.

Summarize example coverage, including unverified outcomes. Keep optional
annotation suggestions separate from defects.

For each finding, cite the affected doc pages and the governing evidence: the relevant spec section for correctness drift, or the description, destination, ordering context, and `ai/topics/docs.md` contract for learning-path, coverage, reachability, and link-structure findings.

**Default: report only.** If invoked with a fix-it directive, follow [`ai/topics/audit-fix-mode.md`](../../topics/audit-fix-mode.md).
