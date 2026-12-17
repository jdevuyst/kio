---
name: update-ci-scheduling-hints
description: Review recent Kio CI runs for cold-start scheduling improvements. Add, revise or remove case duration and memory hints, and verify the effect.
allowed-tools: Read, Grep, Glob, Bash, Edit, Write, Skill
---

# Update CI scheduling hints

Apply the [scheduling requirements](../../topics/local-ci.md#ci-scheduling-requirements)
and [history rules](../../topics/ci-development.md#scheduling-history).
Use this review when a case repeatedly finishes long after other workers
go idle, when memory pressure recurs, or when a case or runner changes
enough to call earlier advice into question. Review existing hints as
well as unmarked cases.

## Find repeatable exceptions

1. Start with recent comparable runs. Keep the revision, selection,
   host draws, tool versions, cache state, competing load and machine
   separate. A cold scheduler can still have warm compiler caches.
   Prefer ordinary successful runs. Exclude failures, retries, interrupted
   runs and one-off setup. Check that every expected job has a measurement
   before drawing conclusions about the end of the run.
2. Use the [scheduler statistics](../../../ci/README.md#scheduler-statistics)
   and retained logs. Each `TIMING` line in `run.log` contains a JSON object.
   If measurements are missing, request `--scheduler-stats --keep-logs=DIR`
   on the next relevant run. Keep raw logs local. Avoid extra builds just
   to populate history.
3. For duration, compare `service_us` within comparable work. Check
   `queue_us` and shared setup before blaming the case. Use `start_us`
   plus `occupied_us` for finish order. Look for work that could overlap
   other jobs if started sooner. A long wait for a compiler alone is
   poor evidence for early dispatch.
4. For memory, compare sampled `peak_bytes` with similar jobs. Check
   sample counts, overlapping processes and pressure. Missing samples
   give no evidence either way. Time alone says nothing about peak memory.
   A garbage collector may use spare memory to delay collection. Compare
   similar work under different headroom and check isolated runs before
   turning an observed peak into a shared estimate or case hint.
5. Rank jobs within each run for each property separately. Compare
   relative ranks and ratios to typical peers across repeats on each
   machine. Give each machine equal weight. Investigate disagreements
   by backend, cache state and machine size. Leave machine-specific
   effects to local learning. State limits when only one machine or one
   backend is represented.

## Change only what the evidence supports

- For a repeatable case-wide exception, use the [case file](../../../test-data/README.md)
  with just the supported properties. Keep the reason independent of a
  particular machine. If a whole class is expensive because of a shared
  operation, review that operation and its scheduler policy before
  marking individual cases.
- Check the reverse direction too. Look for changed inputs, a removed
  bottleneck, or repeated evidence that an existing exception has become
  ordinary. Remove each stale property and delete the file when neither
  remains. Starting early can itself hide a long tail. Compare actual
  work and run a control before dropping a hint for that reason.
- If evidence conflicts or is too thin, leave the hint unchanged and
  explain which observation would settle the question.

## Verify

Use [run-ci](../run-ci/SKILL.md) for a matched comparison with and without
the change. Include ordinary peers, hold seeds and cache conditions
steady, alternate order, and use automatic resources. Use `--no-history`
for cold dispatch. Check a repeat with comparable local history too.
Confirm identical coverage, host selections, verdicts and report order.
Compare elapsed time, final idle time, waits and pressure. Revisit a
change that shifts the delay elsewhere or worsens a warm run. Report
which hints changed or stayed, the evidence for each decision and any
limits on the comparison. Follow [cleanup guidance](../free-disk-space/SKILL.md)
for temporary logs and builds.
