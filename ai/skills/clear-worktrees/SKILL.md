---
name: clear-worktrees
description: Retire verified obsolete Kio worktrees and disposable build or CI output, including finished case copies and temporary experiments.
allowed-tools: Read, Grep, Glob, Bash, Skill
---

# Clear worktrees and run output

Apply [disk headroom](../../topics/local-performance.md#disk-headroom) and
the [resource checks](../free-disk-space/SKILL.md#before-removal) where the files
live. Match registered paths with `git worktree list --porcelain`. Include
temporary clones, frozen binaries and run directories outside the checkout.
Measure each candidate on its own filesystem.

Check the [handoff or investigation](../../topics/scratchpad.md#cleanup-notes)
for temporary paths, detached tips and evidence to retain. Update it when
a checkout or its outputs are retired.

For a worktree, check its branch or detached tip, recovery refs, unpushed
history, tracked changes, untracked and ignored files, locks and active
users. Confirm the work has landed or has an explicitly retained recovery
path and the checkout is no longer needed. Preserve unique work, notes and
evidence. Remove an eligible registered checkout with `git worktree remove`
from another checkout. Leave locked or dirty trees and branches alone.
Use [clear-caches](../clear-caches/SKILL.md) for rebuildable caches when
the checkout itself is still needed.

The [native compile path](../../topics/ci-development.md#compile-a-named-success-case)
owns the shared `typed/` cache in
`scratchpad/ci/<machine>/runs/<run-id>/work/` in the executing worktree.
Keep it until all workers drain. Each script owns a sibling of `work/`
named `case-<ordinal>/`, including a case copy, temporary files and a
private cache. The runner removes it after the invocation unless the
verdict failed and the caller requested `--keep-failed`. Keep requested
failure evidence until diagnosis is complete. After a crash or interruption,
check the owning run and any surviving children before reclaiming abandoned
directories. Leave sibling logs and other cases alone.
[Named host runs](../../topics/ci-development.md#run-a-named-host-golden)
remove their `<host>-<ordinal>/` stages and `runners/<host>/<baseline>/<version>/`
caches there on exit. Each `CACHE_HIT_ON_RERUN` probe removes its private
`replay-<host>-<ordinal>/` build and cache after the comparison, including on failure.
The `WARM_REBUILD_STABLE` check owns `recheck-<ordinal>/` until both
compiler calls finish. It removes the copy even on divergence.
Castle comparisons remove `roundtrip-<host>-<ordinal>/` after reading both
artifact trees. Check both compiler processes before treating a stage as idle.
The run also owns `warnings-<ordinal>/`. All hosts of one case write
reports there. Wait for the last host and the Python inventory check
before reclaiming it. Normal run cleanup removes the reports.
After an interruption, check for surviving `kio-ci`,
compiler, fetch, checker and host runner processes and open files. Preserve the surrounding logs and machine records.

For CI scratch, match the run plan and results to the actual directory.
A finished case's private copy can be reclaimed during unrelated work only
when every assigned check and consumer has finished successfully, output
and logs are retained, and no pending comparison, retry or reader needs it.
Keep failed or partial cases, shared inputs, runner caches and supervisor
records. For temporary experiments, verify provenance and reproducibility.
Recheck each path before removal and report actual space recovered.
