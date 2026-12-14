---
name: free-disk-space
description: Investigate disk pressure or meet a space target on a development or CI machine. Select safe, scoped cleanup across storage owners.
allowed-tools: Read, Grep, Glob, Bash, Skill
---

# Free disk space

Distinguish an increase in available space from a target for total free space.
Measure the goal on the constrained filesystem. Check the
checkout, temporary storage and cache volumes. For a VM or remote run, check
both the execution filesystem and its backing store. A guest can report
ample space while its host is full. Record available bytes before cleanup.

Use the [cleanup inventory](../../topics/caches.md#cleanup-inventory).
Inspect the large consumers on the constrained volume, including hidden
directories. Locate registered worktrees, package and runner caches, retained
CI output, private notes and any relevant containers, images or VM disks.
Follow overrides and actual mounts. Count shared files once where possible.
Separate apparent file sizes from space the filesystem could return.
Include [temporary recovery copies](../../topics/scratchpad.md#temporary-recovery-copies)
wherever stored, including leftovers that predate the inventory. Review
why each was kept, verify any replacement, and record the disposition.
When retaining a new copy, record its purpose and review trigger at creation.

Choose the least disruptive candidates that can reach the goal. Follow the
linked procedure for **each selected row**, including specialized cache
owners and exclusions. Carry the user's scope forward across batches. Apply
the [resource checks](#before-removal) on the owning
machine. Skip uncertain items and continue with independent safe ones. Group
new decisions by what could be lost or disrupted.

Measure free space after each batch. Stop at the goal. Report changes by
machine and filesystem, measured recovery, rebuild or download costs,
protected items and any shortfall. Record gaps in coverage even if another
procedure freed enough space.

## Before removal

Carry the user's existing cleanup scope across batches. Ask together about
new risks outside that scope, such as losing offline access or disrupting
another project. Continue independent safe work. Use these checks on the
machine that owns the data, including when other CI is running.

Use [cleanup notes](../../topics/scratchpad.md#cleanup-notes) as leads.
Where they are missing or stale, use independent evidence or skip the
item. Recheck ownership and update affected records after removal.

1. Resolve the exact resource, owner, size, backing filesystem and recovery
   cost. Check configured paths, mount boundaries, links and parent directories.
   Preserve user changes, unknown data, offline inputs and required evidence.
2. Check the producer, active readers and writers and **future consumers**.
   Inspect plans, remaining checks, other worktrees, retries, reporting and
   restart needs as well as processes, locks and open files. A done marker
   or quiet process list alone cannot establish disuse.
3. Allow authorized cleanup of independent, finished, disposable data during
   other work. Skip uncertain paths. Block a broad wipe that could overlap
   live work. Recheck identity, ownership, scope and use at removal time.
   If a target changed or another process could claim it, leave it alone.
4. Measure free space before and after on each affected filesystem. Stop
   once the requested space is available. Preserve the evidence needed
   to explain what was removed and how to recover it.
