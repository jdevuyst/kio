---
name: run-ci
description: Choose and run local Kio checks for a change, exercise the ordinary gate or reproduce a CI failure.
allowed-tools: Read, Grep, Glob, Bash, Skill
---

# Run Kio checks

Identify the working tree and inputs to test, including relevant local edits.
Read [local CI](../../topics/local-ci.md) and [test selection](../../../TESTING.md).
Respect explicit coverage. For “test my changes”, use the diff and the
[coverage rules](../../topics/local-ci.md#local-gate-coverage) to choose the
smallest sufficient checks. Say why. A formatter migration and a change to
what a case asserts need different evidence.

Prefer [agent-readable output](../../../ci/README.md#follow-a-run).
Start with the exit status and stderr for coverage, failures and retries.
Inspect stdout when you need a successful result or requested data.
Add `--detailed` for live per-check events. For long runs, use `--keep-logs`,
check `exit` and open just the relevant logs. Avoid rereading the same
results in the console and saved files.

Use automatic scheduling for ordinary checks. If a run stalls or
exhausts memory, follow the [contention guidance](../../topics/local-performance.md#machine-shape-and-contention).
When evaluating the scheduler, reproduce and verify with defaults.
Report any manual override and its reason.

- For a repository lint, look up its [native check name](../../topics/ci-development.md#run-individual-repository-checks).
  Use the owning script for checks absent from the list.
- To reproduce a portability build, [compile a named success case](../../topics/ci-development.md#compile-a-named-success-case).
  Check whether the original job also ran a host or a case script.
- To repeat a [castle check](../../topics/ci-development.md#exercise-castle-programs),
  use `castles/NAME` for the program or `castles/NAME --lint-only` to recheck
  its sources without building for a host.
- For [emissions](../../../ci/README.md#check-generated-host-code), run
  `emissions/BACKEND/NAME` with the corresponding backend. Use `poc/NAME`
  for a [library and its demo](../../../ci/README.md#check-proof-of-concept-packages).
  In either suite, `--lint-only` omits the executable checks.
- A named golden runs its required checks. Add `--also-lint` to lint the
  example too. Use `--compare-kio-prime` to compare both compilation routes
  for a buildable package. For [changed goldens](../../topics/local-ci.md),
  cover every applicable host and verifier.
- For the usual integrated gate, use `kio-ci test run` with local discovery and one
  backend per case. Reproduce hosted Linux coverage with `--profile=linux-ci`. Check the implementations actually drawn. Exercise affected
  backends explicitly and fill in missing case/backend pairs. Keep case scope,
  backend selection and version coverage independent. State all three
  before a broad run. When preparing a push, follow the [coverage decision](../prepare-commits/SKILL.md#check-recent-validation)
  through release and rerun checks affected by subsequent changes.
- For a failure, read the original per-check log, revision, environment and
  seeds. Replay the failing operation first. Keep exact selectors anchored.
  Preserve the original failure and report the rerun separately.
  For a scripted case, add `--keep-failed` on a focused native rerun to
  inspect its files. Record the retained path and when it can be removed.
- For container requests or missing host tools, use
  [run-container-ci](../run-container-ci/SKILL.md) with the selected scope.
  Offer only the missing coverage when that suffices. Check the full-matrix
  approval rule before expanding a run. A release uses the
  [release gate](../publish-release/SKILL.md#prepare-before-freezing).

Check [tool setup](../../topics/local-tools.md), configured compiler caches
and [disk headroom](../../topics/local-performance.md#disk-headroom).
Use a [durable run](../../topics/local-ci.md#durable-broad-runs) for long
checks. Follow through to the actual exit status and final summary, keeping
logs through failures and interruptions. Account for every requested check.
Report the available and tested languages, coverage gaps, result, log location
and a reproducible failure command. Recheck affected results after repairs.
