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

- For the usual integrated gate, use `sh ci/all.sh --sample-impls` with local
  discovery. Check the implementations actually drawn. Exercise affected
  backends explicitly and fill in missing case/backend pairs. Keep case scope,
  backend selection and version coverage independent.
- For a failure, read the original per-check log, revision, environment and
  seeds. Replay the failing operation first. Keep exact selectors anchored.
  Preserve the original failure and report the rerun separately.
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
