---
name: audit
description: Run every audit-* skill and produce a single rolled-up report
disable-model-invocation: true
allowed-tools: Read, Grep, Glob, Bash, Skill
---

# Full audit

Run every `audit-*` skill in this repo and combine the findings into a single prioritized report.

This is the umbrella entry point: **every `audit-*` skill is intended to be invoked by `/audit`**. When a new `audit-*` skill is added, wire it into § 2 (Order) below so the umbrella keeps running it. The `audit-skills` skill cross-checks this — every `audit-*` directory under `ai/skills/` must be referenced here.

Run Tiers 1–6 by default, including for a full audit. For expensive
optional checks, follow the [scope rule](../../topics/local-ci.md#scope-of-optional-checks).
A full audit always accounts for omitted work in its final report.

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
7. **Optional reports.** `--with-harnesses` selects fuzzing, generated-test
   coverage and normalizer reachability. Mutation testing is expensive
   enough to require a specific request for it or for all four reports,
   even in a full audit. Respect a named subset. [Check feasibility](../audit-reports/SKILL.md#check-feasibility)
   before launching any report.

## 3. Run

Invoke each skill via the Skill tool. Collect each skill's report.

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

Output the combined report. Include a coverage section even when
there were no findings. Account for every optional report and any
other check omitted, interrupted or narrowed because of cost. State
what ran, what remains unverified and why. For expensive omissions,
[quantify the cost](../../topics/local-ci.md#scope-of-optional-checks)
when possible. Distinguish user exclusions from cost decisions and
tool failures. A harness self-test does not count as a campaign.

**Default: report only.** If invoked with a fix-it directive, follow [`ai/topics/audit-fix-mode.md`](../../topics/audit-fix-mode.md) — pass the directive through to each sub-skill, then produce a single combined report of what was fixed across all of them.

If a tier is empty, skip it.
