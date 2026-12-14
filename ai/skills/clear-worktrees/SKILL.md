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

For CI scratch, match the run plan and results to the actual directory.
A finished case's private copy can be reclaimed during unrelated work only
when every assigned check and consumer has finished successfully, output
and logs are retained, and no pending comparison, retry or reader needs it.
Keep failed or partial cases, shared inputs, runner caches and supervisor
records. For temporary experiments, verify provenance and reproducibility.
Recheck each path before removal and report actual space recovered.
