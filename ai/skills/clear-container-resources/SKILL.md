---
name: clear-container-resources
description: Clean up Kio container runs, images, build caches and VM resources safely on local or SSH hosts. Use after a run or for targeted recovery.
allowed-tools: Read, Grep, Glob, Bash, Skill
---

# Clear container resources

Read the [resource checks](../free-disk-space/SKILL.md#before-removal) and
[machine notes](../../topics/scratchpad.md#ci-machines). Identify the engine
endpoint, user, namespace and VM. For SSH, reconnect to the recorded host
and check the same engine there. Verify run IDs against live objects. A
matching name, age or stopped state alone proves neither ownership nor disuse.

Use the [run record](../../topics/scratchpad.md#cleanup-notes) to locate
transfers and temporary mounts. Record removals, restored settings and
anything left for the next operator.

Include the installed engine, VM manager and guest helpers even when the
last instance is gone. Compare the host package manager's receipts with
[installation history](../../topics/scratchpad.md#ci-machines) and check
[retained tool discovery](../clear-unused-toolchains/SKILL.md#locate-retained-tools).
Record the manager and location for software retained outside the search path.

1. Measure host space, guest filesystems and engine usage. With Docker,
   `docker system df -v`, `docker ps -a --no-trunc` and `docker image ls
   --digests` help separate shared layers and private writes. Inspect mounts,
   volume consumers, image references, snapshots and active builders. Use the
   installed engine's equivalents elsewhere. Never assume a Docker daemon.
2. On completion, failure or cancellation collect logs, exit records and
   required outputs outside the disposable environment. Verify the copies.
   Protect interrupted work and inputs needed for reproduction or restart. A lost
   SSH connection is not a cancellation.
3. For spent private case copies, use [run output](../clear-worktrees/SKILL.md).
   Stop only the finished run's processes. Recheck immutable IDs before
   removing run-owned containers, temporary images, isolated volumes,
   transferred inputs and working copies. Check writable layers and distinguish
   named volumes from bind mounts. Removing a container does not authorize
   deleting a host mount. Keep reusable installations and warm caches.
4. List superseded Kio base images, tags, build caches and abandoned guests.
   Reclaim an in-scope copy only after checking references, other projects,
   running builds, offline use and rollback. Remove the exact object or
   obsolete tag. Avoid global prune, forced removal and deleting an engine's
   storage files by hand. Leave shared layers and unselectable builder caches
   alone. Retiring software or a persistent VM needs scope covering that
   installation, its consumers and any unique data.
5. Restore temporary settings. Stop a VM started by the run once its users
   have finished. For a sparse disk, check the manager's supported trimming
   or compaction procedure and its shutdown requirements. Measure physical
   recovery on the host separately from space freed in the guest. Report
   remaining consumers, retained resources and any restoration still due.
