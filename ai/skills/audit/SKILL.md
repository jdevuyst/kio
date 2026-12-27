---
name: audit
description: Review the repository in standard, thorough or extreme mode and report findings, evidence and omissions
disable-model-invocation: true
allowed-tools: Read, Grep, Glob, Bash, Skill
---

# Repository audit

Review the whole repository and combine the findings into one prioritized
report. Include every `audit-*` skill in [the review order](#2-order).
The [skills audit](../audit-skills/SKILL.md) checks this list.

## Choose a mode

| Mode | When to use it | What to include |
| --- | --- | --- |
| `standard` (default) | Routine review during a normal development session | Review the code, contracts and existing evidence. Use focused checks to resolve specific doubts. |
| `thorough` | Release preparation or a longer unattended run | Also investigate the riskiest changes in depth. Plan fresh fuzzing, generated-test coverage and normalizer reachability reports. |
| `extreme` | An investigation worth running overnight or longer | Also plan a mutation campaign with time to investigate survivors. Include useful reports too costly for a thorough review. |

Use the mode the user chose. If “full” or “complete” leaves the scope
unclear, explain the difference and ask once. Respect a named subset,
exclusions and any explicit limits. A request for a particular report
does not expand the rest of the audit.

The modes describe the intended use. They impose no fixed time limits.
Plan for the whole run, including setup, contention and analysis. Before
running reports, [estimate the work needed for a useful result](../audit-reports/SKILL.md#check-feasibility).
If an optional report no longer fits, explain the cost and the question
left open. If required work exceeds expectations, flag it and propose a
way to finish. Never silently reduce coverage to meet an estimate.

## 1. Discover

List directories under `ai/skills/` matching `audit-*`, excluding `audit` itself. For each, read its `SKILL.md` to understand scope.

## 2. Order

Run the skills in an order where earlier findings inform later ones:

1. `audit-skills`, `audit-agents-md`, `audit-local-running-guidance` first — surface gaps in audit coverage, AGENTS.md structural integrity, and the local-running topic split before relying on the others.
2. `audit-no-leak`, `audit-no-future-extensions`, `audit-versioning` — mechanical and fast; surface concrete fail/pass signals.
3. `audit-github`, `audit-install`, `audit-website`, `audit-bundled-docs`, `audit-issues`, `audit-readme`, `audit-design`, `audit-backends-shape`, `audit-backend-family-conformance`, `audit-upgrade-deps` — repo-shape audits (`audit-upgrade-deps` covers the dependency surface; `audit-bundled-docs` covers the installed offline bundle).
4. `audit-spec-drift`, `audit-docs-drift`, `audit-blog-history`, `audit-host-docs-snippets`, `audit-kio-guide`, `audit-comment-quality`, `audit-prime-grammar`, `audit-cli-output`, `audit-lsp-completion`, `audit-editor-tooling` — contract / docs / chronological blog truth / Kio-authoring guide / comment / Kio'-grammar / CLI-output / editor alignment (`audit-cli-output` covers diagnostics, native fixes, general output and `--help`; `audit-lsp-completion` checks completion eligibility/identity; `audit-editor-tooling` checks remaining protocol semantics, grammar integration and editor lifecycle. Both tooling audits inspect source and existing evidence without launching harnesses by default; `audit-host-docs-snippets` covers the host-fence gate's coverage).
5. `audit-proofs`, `audit-open-world`, `audit-generated-binder-hygiene`, `audit-surface-forms-survival`, `audit-surface-forms-usage`, `audit-spine-vs-algebraic`, `audit-refl-intrinsic-constructors`, `audit-partial-implementations`, `audit-dead-elaborator-machinery`, `audit-ir-family-coverage`, `audit-compiler-performance` — deep language-invariant and compiler-performance architecture audits.
6. `audit-test-strategy`, `audit-runner-host-fidelity`, `audit-corpus`, `audit-backend-completeness`, `audit-package-coexistence`, `audit-poc-docs-sync`, `audit-runner-arg-safety` — corpus-shape audits; rely on the spec-drift and prime-grammar passes to know what should be covered. `audit-backend-completeness` builds the (shape × backend × direction) runtime-coverage matrix; `audit-package-coexistence` keeps the two-package coexistence witness honest; `audit-runner-arg-safety` checks the untrusted-contrib attack surface (run.args tokens reaching the runner, run.sh sandbox escapes).
7. `audit-reports` — account for all reports. Run only the selections from
   [the chosen mode](#choose-a-mode) and the user's explicit instructions.
   In a standard audit without a report request, review existing results
   and identify any gaps without launching a campaign.

## 3. Run

Apply the [Markdown audience guide](../../topics/audience.md) when reviewing
prose in each skill's scope. Report the reader's goal, the passage that
loses sight of it and where any misplaced material belongs. Combine
overlapping findings across skills.

Follow each skill's instructions within the agreed scope. Collect its
findings and note which evidence was reused. For test and proof steps
in any skill, first check whether existing results match the source,
tools, configuration and workload relevant to the claim. Run fresh
checks for gaps that affect the verdict, changed inputs without matching
evidence, explicit requests and required gates.
[Review the proof obligations](../audit-proofs/SKILL.md) in every mode.

Run only the report campaigns selected in step 7 of the review order.
That selection takes precedence over standalone skill defaults.

## 4. Combine

Produce a single rolled-up report:

- **Severity tiers**, top to bottom:
  1. **Contract violations** — broken open-world, surface-form leaks into Kio', spec ↔ impl divergence on documented behavior.
  2. **Hard-rule breaches** — scratchpad references, missing version mirrors, backend-page shape gaps, misreported issue status, partial-implementation carve-outs.
  3. **Drift** — docs lagging specs, recent commits without paired spec / docs / test updates.
  4. **Hygiene** — TODO sweeps, SKILL.md frontmatter issues, stale annotations.
  5. **Coverage gaps** — spec features without tests, AGENTS.md sections without audit skills.

- **Deduplicate** — if multiple skills flag the same file or rule, merge the findings.

- For each finding, cite:
  - File and line.
  - The rule / spec section violated.
  - Which audit skill surfaced it.

## 5. Report

State the mode and total elapsed time. For each report give elapsed time,
useful work completed and what the result changed or ruled out. Identify
inconclusive results even when the command succeeded. If repeated runs
show a report no longer fits its mode, revisit its placement and
[check the report and its instructions together](../../topics/ci-development.md#verify-optional-reports).

Include a coverage section even when there were no findings. Account
for every optional report and any other check omitted, interrupted or
narrowed because of cost. Distinguish user exclusions from cost decisions
and tool failures. A harness self-test does not count as a campaign.

For costly omissions and every interrupted, narrowed or inconclusive
report, explain what question remains open and
[estimate the work still needed](../../topics/local-ci.md#scope-of-optional-checks)
to answer it. When no credible estimate is possible, say what is missing.

**Default: report only.** If invoked with a fix-it directive, follow [`ai/topics/audit-fix-mode.md`](../../topics/audit-fix-mode.md) — pass the directive through to each sub-skill, then produce a single combined report of what was fixed across all of them.

Omit empty severity groups.
