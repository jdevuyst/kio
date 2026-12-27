---
name: audit-reports
description: Run selected reporting harnesses or all four, interpret their evidence, and propose bounded follow-ups for mutation, fuzzing, generator coverage, and normalizer reachability
allowed-tools: Read, Grep, Glob, Bash
---

# Reporting audit

Use the [report registry](../../../ci/src/reports.rs) to run the informational analyses. Run `kio-ci report list` to see the available names. Build [the local binary](../../topics/ci-development.md#verify-standalone-commands) if needed. Use `kio-ci report run <name> --help` for report options.

When invoked through the [repository audit](../audit/SKILL.md#choose-a-mode),
use its selected reports. When invoked directly without a named selection,
run fuzzing, generator coverage and normalizer reachability. Include mutation
testing for `extreme` or an explicit request for mutation or all reports.
Respect a named subset and exclusions. Read the corresponding procedures.

| Report | Procedure |
| --- | --- |
| Semantic-core mutation and optimizer firing | [references/mutation.md](references/mutation.md) |
| Parser and lexer fuzzing | [references/fuzz.md](references/fuzz.md) |
| kio-gen marginal coverage | [references/kio-gen-coverage.md](references/kio-gen-coverage.md) |
| Production normalizer reachability | [references/normalizer-reachability.md](references/normalizer-reachability.md) |

Anchors: [`AGENTS.md`](../../../AGENTS.md) § Universal rules — Optimizations are justified, not assumed; Bugs surface; never hide them; Account for findings. Generator coverage also anchors [`TESTING.md`](../../../TESTING.md) § Coverage tracking. Reports locate missing evidence; they do not establish semantic conformance, performance wins, or correctness by themselves.

Check `kio-ci test run smoke-reports` after changes to the harnesses. Check the list of skipped tools before claiming that a tool-dependent probe passed. If an installed helper was skipped, [activate it in the calling shell](../../../ci/README.md#check-the-optional-reports) and repeat the smoke check. Start `test run` directly so it can acquire its own work slots.

For coverage, check `kio-ci toolchain verify rust --helpers=cargo:cargo-llvm-cov`
before measurement. The [coverage setup](../../../ci/README.md#check-the-optional-reports)
includes the selected compiler's LLVM tools. A setup prompt or installation
during a report is a failure even if subsequent runs succeed.

Before execution, read [`local-tools.md`](../../topics/local-tools.md) and [`local-ci.md`](../../topics/local-ci.md). Inspect selected harness flags, actual scope, prerequisites, and preservation behavior. Report missing pinned tools before installing them; follow existing session authority for provisioning. Use the configured temporary root and compiler-cache readiness rules. Run selected harnesses sequentially, recording the commit/worktree state, tool versions, commands, budgets, selected implementations/cases, and retained artifacts. Inspect failures before continuing dependent work. Do not substitute `kio-ci report run all` when a subset or different budgets are requested.

## Check feasibility

Before starting each report, state the question and the evidence that
would answer it. Check previous runs on comparable inputs and hardware.
Account for setup, usable throughput and disk space. For [mutation testing](references/mutation.md#exploratory-run),
estimate the cost of completed test verdicts across the selected passes. For fuzzing, check actual executions per target
and budget build time separately. For coverage, allow time for all
required cohorts, exports and validation. Follow the [test logs](../../../ci/README.md#check-the-optional-reports)
while a cohort runs and verify its final results separately. A partial comparison can
mislead even when both exports are readable.

If the planned run cannot answer the question, explain why before
spending the budget. Use a narrower run only if it answers the same
question within scope. Otherwise propose the time needed or defer that
report and continue independent work. Keep explicit budget limits.
Afterward compare the actual usable evidence with the plan. Report a
shortfall even if the command exited successfully. For an interrupted,
narrowed or inconclusive report, name the question still open and
[estimate what it would take to answer it](../../topics/local-ci.md#scope-of-optional-checks).
If there is too little evidence to estimate, explain why.

When changes to Kio or its tests invalidate a report's scope, cost
assumptions or success criteria, [repair the report and its instructions](../../topics/ci-development.md#verify-optional-reports)
together. In a read-only audit, record the affected code and guidance
and the evidence needed to verify a repair.

## Execute and interpret

Respect the selected workload and any time limit the user gave. Report [expensive omissions with their cost](../../topics/local-ci.md#scope-of-optional-checks). A request to run all reports does not authorize an unbounded mutation campaign or a repository-wide full implementation matrix: check aggregate scope against AGENTS.md before launching. Preparation-only requests permit source inspection and planning, not instrumented execution.

Combine selected findings without losing raw evidence or scope: distinguish harness failures, incomplete runs, test gaps, proven equivalents, unresolved outcomes, and stale artifacts. Cite artifact paths and exact source/mutant/input evidence; report skipped reports and remaining uncertainty. Compare prior runs only when source, tool, configuration, and coverage selection make the comparison meaningful. Never turn a bounded sample or a green infrastructure smoke into an exhaustive claim.

Default: report only; report execution may create its normal ignored artifacts, but findings do not authorize source edits, artifact deletion, tracker changes, or commits. With an authorized fix directive, read [`audit-fix-mode.md`](../../topics/audit-fix-mode.md), classify each finding against the effective authorized contract, and repair only findings within that directive. Unresolved contract/design choices remain decisions for the user. Verify regression fail-before/pass-after at the appropriate layer and follow exact full-matrix golden coverage rules; rerun only affected reports with a stated budget. Preserve bug-exposing goldens and raw campaign evidence. Summarize fixes, validation, and unresolved findings without changing commit/sign-off/push policy.
