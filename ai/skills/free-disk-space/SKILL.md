---
name: free-disk-space
description: Inspect or reclaim disk space from builds, caches, tools, worktrees, containers, VMs and temporary output. Respect exclusions and preview-only requests.
allowed-tools: Read, Grep, Glob, Bash, Skill
---

# Free disk space

Start with the caller's scope. For example, “Inspect only”, “Clear the
runner cache for Rust” and “Reclaim 10 GiB without touching containers”
are different requests. For inspection, stop after reporting candidates.
For targeted cleanup, go directly to the matching [inventory entry](../../topics/cleanup.md#cleanup-inventory)
and [removal checks](#before-removal). Carry exclusions through every step.
Never expand the scope just to meet a space target.

Distinguish an increase in available space from a target for total free space.
Measure the goal on the constrained filesystem. Check the
checkout, temporary storage and cache volumes. For a VM or remote run, check
both the execution filesystem and its backing store. A guest can report
ample space while its host is full. Record available bytes before cleanup.

Use the [cleanup inventory](../../topics/cleanup.md#cleanup-inventory).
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
   or quiet process list alone cannot establish disuse. A branch or idle
   checkout alone does not establish a future need either. Warn about
   reinstalling reproducible tools. Describe retained space by path, size,
   reason and next action, even when the requested space has been freed.
3. Allow authorized cleanup of independent, finished, disposable data during
   other work. Skip uncertain paths. Block a broad wipe that could overlap
   live work. Recheck identity, ownership, scope and use at removal time.
   If a target changed or another process could claim it, leave it alone.
4. Measure free space before and after on each affected filesystem. Stop
   once the requested space is available. Preserve the evidence needed
   to explain what was removed and how to recover it.

## Caches and generated output

Use the [package](../../topics/cleanup.md#packages) and
[checkout](../../topics/cleanup.md#checkout-and-shared-stores) rows for the
command and exclusions. Use the tool's inventory and preview. Match the
actual checkout, compiler, package and overrides. Compare the result with
the preview. Reinspect skipped or busy entries before retrying. Never
substitute recursive deletion for a refused cleanup.

For combined checkout cleanup, use the [bulk preflight](references/cache-preflight.md)
on Unix to check for independent builds. On other systems inspect equivalent
process and open-file information. If the scope is uncertain, handle only
independently verified resources. Use the [fixture cleanup command](../../../ci/README.md#clean-a-checkout)
to find a compatible compiler. Prefer an installed one when disk space is tight. Keep the launcher usable.

Require authority to lose any edits or backups in disposable output.
Check other projects and pending offline use before collecting Git
dependencies or the license catalog. Check older checkouts for unique work.

Java and Swift package tests can populate stores outside the checkout.
Check the configured Maven local repository (usually `~/.m2/repository`)
and the SwiftPM cache (on macOS, typically `~/Library/Caches/org.swift.swiftpm`).
These belong to the user and may serve unrelated projects or offline builds.
Exclude them from checkout cleanup. Only remove entries with separate
authorization and after checking other consumers.

### Shared test-runner artifact cache

Use the [runner commands](../../../ci/README.md#reclaim-runner-artifacts)
with the same cache root as the run. Check other worktrees first. Prefer
a targeted preview such as [these examples](references/cache-preflight.md#shared-test-runner-artifact-cache).
Use the aggregate selection only when the request covers every partition.
Keep adjacent Git downloads and unrecognized files.

### Distribution builds

Inspect `kio-rs/dist/target/` and target overrides separately. Protect
release artifacts, manifests, signatures and inputs for verification or
retries. Only when the entire directory is disposable and in scope use
`kio-ci exec cargo clean --manifest-path kio-rs/dist/Cargo.toml`.

## Installed tools

Start from the [tool store and download selections](../../topics/cleanup.md#checkout-and-shared-stores).
Run `kio-ci toolchain list --installed` in each relevant store. Preview
`kio-ci toolchain uninstall --obsolete --dry-run` in the checkout whose
pins matter. Review the other worktree warnings. An idle checkout may
need to reinstall. Use `--keep-worktree-pins` when those pins must survive.
Reserve `--all` for a request covering the entire managed installation.
Check independent users before removing tools or shared downloads.
Verify retained tools offline and account for remaining bytes.

### Locate retained tools

Compare actual stores with [machine records](../../topics/scratchpad.md#ci-machines)
in the original checkout. Check old roots, external helpers, manager receipts,
direct installs and earlier proof tools. Include software left after retiring
a VM. For `wasm-pack` check `WASM_PACK_CACHE` and the default user cache
for `wasm-bindgen`, its test runner and `wasm-opt`. Keep their libraries
together. Verify paths and versions from a fresh shell. Record how to find
retained installations and update authorized notes.

Inspect interrupted downloads separately. Check `setup.lock/pid` and
surviving children on the execution host before reclaiming abandoned staging
files. Include VS Code Server `.download-*` directories. Age alone does
not establish ownership.

## Worktrees and run output

Match `git worktree list --porcelain` with the [handoff](../../topics/scratchpad.md#cleanup-notes).
Check detached tips, unpushed commits, recovery refs, locks, tracked changes,
untracked and ignored files. Verify that the work landed or has an explicit
recovery path. Preserve unique work and evidence. Use `git worktree remove`
from a different checkout. Leave dirty or locked trees and branches alone.

For an interrupted [CI run](../../topics/cleanup.md#runs-and-infrastructure),
check the execution host, final `exit` file, `run.log`, processes, surviving
children and open files. Missing status is inconclusive. Wait for every
consumer of typed modules, host builds, warning inventories, cold and warm
comparisons, round trips and rechecks. A finished private case copy can
go during unrelated work only once its assigned checks succeeded, logs
are retained and no retry or reader needs it. Protect failed cases, shared
inputs, requested logs and supervision records.

For [website browser checks](../../topics/local-tools.md#website-browser-tasks),
keep requested captures and preserve failure reports and screenshots until
diagnosis is complete. Verify the run owns any leftover profile and private
home and the browser has exited before reclaiming them.
For interrupted website tests, confirm ownership of each temporary
directory and wait for the test process to exit. Check for a history
site inside the fixture or in a separate `website-history-site.*`
directory. Its `node_modules` link points into the checkout. Remove only
the temporary tree, without following links or junctions.

The [generator tests](../../../ci/infra/kio-gen-rs/tests/determinism.rs)
remove their temporary `kio-gen-determinism-*` directories on exit.
After an interruption, confirm which run created the directory and
that the test and its children have exited. Preserve any failure evidence
and leave user-selected generator output alone.

## Containers and VMs

Check [machine records](../../topics/scratchpad.md#ci-machines), including
temporary settings, mounts and transfers. On SSH hosts reconnect to the
same engine, user and namespace. A disconnect does not cancel a run.

1. Measure host, guest and engine usage. Inspect exact object IDs, active
   builders, consumers, snapshots, bind mounts and named volumes. For Docker,
   start with `docker system df -v`, `docker ps -a --no-trunc` and
   `docker image ls --digests`. Use the owning engine elsewhere.
2. Verify results, logs and exit records outside the disposable environment.
   Protect interrupted work. Recheck IDs and remove only spent run-owned
   containers, temporary images, isolated volumes, transfers and working
   copies. Never infer authority over host mounts from the container.
3. Review superseded images, tags, build caches and guests for references,
   offline use, rollback and other projects. Use exact engine operations.
   Avoid global pruning, forced removal and hand-editing engine storage.
   Retiring software or a persistent VM requires scope covering its users
   and any unique data.
4. Restore settings. Stop a VM started by this run after its users finish.
   Check supported sparse disk trimming or compaction and shutdown rules.
   Report physical recovery on the host separately from guest free space.

## Private output

Apply the [exclusions](../../topics/cleanup.md#exclusions). Only measure
`scratchpad/orphaned/` unless the maintainer specifically requests cleanup
there. Preserve decisions, drafts, handoffs, notes, unique outputs and
proof and blog evidence. Report sizes without disclosing private content.
Check incoming references and holds. Update the owning record when retiring
identified disposable files. Never wipe a directory of notes.

- Keep findings, profiles, triage and unfinished [audit reports](../../../ci/README.md#check-the-optional-reports).
  Retire reproducible coverage builds only after verifying exports. Keep
  `mutation/in-place.lock` and any `mutation-sources/` backups until
  restoration and concurrent edits have been checked. Leave the lock in place.
- Match diagnostic traces to a finished trial on the primary checkout
  or the recorded scheduler root. Verify all writers have exited before
  removing that trial's JSONL files. Leave the queue, claims, locks, feedback
  and other trials alone.
- Leave ordinary [history pruning](../../topics/ci-development.md#scheduling-history)
  to the runner. For explicit cleanup verify the machine, checkout, record
  format and job timings. Check readers and writers before removing completed
  records. Preserve unknown files and links.
