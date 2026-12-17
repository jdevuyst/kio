# Caches

Pointer: read when reasoning about build/test caches or under disk pressure. This page is a **routing index** — every cache in the dev loop, what it accelerates, where it lives, and its blast radius — and it routes to the owning doc for mechanics. This page owns cleanup registration. Each linked procedure owns its mechanics. If they disagree, check the resource and correct the index.

| Cache | Accelerates | Location | Blast radius | Clearing | Mechanics live in |
| --- | --- | --- | --- | --- | --- |
| Native CI scheduling history | ordering of parallel jobs | [machine directory](scratchpad.md#ci-machines) under `scheduling/` | checkout and machine | automatic expiry and [clear-scratchpad-output](../skills/clear-scratchpad-output/SKILL.md) | [scheduling history](ci-development.md#scheduling-history) |
| Native CI typed modules | reuse within one compile run or one frontend script | `typed/` and `script-<ordinal>/` under `scratchpad/ci/<machine>/runs/<run-id>/work/` | one run in the executing worktree | automatic after workers finish, [clear-worktrees](../skills/clear-worktrees/SKILL.md) for interruptions | [native compile checks](ci-development.md#compile-a-named-success-case) |
| Kio semantic build caches (package-check, typed-module, equiv, enriched-IR, emit/artifact, Kiodoc snippet) | warm `kio check` / `build` / `test` / `doc` | `out/.kio-cache/` per package workdir (`kio cache path pkg` prints it) | worktree-local | `kio cache clear pkg` at the package root; `kio cache gc pkg` sweeps; `--no-cache` bypasses per run | [`specs/cli.md`](../../specs/cli.md) § `kio cache <subcommand>` (user contract); [`local-ci.md`](local-ci.md) § Kio-semantic caches (keying, CI isolation); [`implementation.md`](implementation.md) § Compiler performance architecture (layer inventory) |
| Shared Git downloads | dependencies and license templates | [per-user Git store](../skills/clear-caches/SKILL.md#shared-git-downloads) | per user | selected mirrors only | [CLI](../../specs/cli.md#kio-cache-clear) |
| Test-runner artifact cache | compiled per-golden binaries, reused across runs and sibling worktrees | `$XDG_CACHE_HOME/kio/<suite>/<target>/`, else `~/.cache/kio/…` | machine-shared | rarely — [`clear-caches`](../skills/clear-caches/SKILL.md#shared-test-runner-artifact-cache) uses [`kio-ci cache gc` or `clear`](../../ci/README.md#reclaim-runner-artifacts) per suite and backend; `KIO_TEST_RUNNER_BUILD_CACHE_SIZE` bounds it, `--cache-base` pins a run worktree-local | [`ci/infra/kio-test-runner-rs/README.md`](../../ci/infra/kio-test-runner-rs/README.md) § Runner build cache and compiler wrappers; [`local-tools.md`](local-tools.md) § Compiler cache; user-facing note in [`INSTALL.md`](../../INSTALL.md) § Caches |
| sccache | object-level `rustc` caching (Cargo builds and the Rust runner's artifact-cache misses) | `~/.cache/sccache` (or `$XDG_CACHE_HOME/sccache`) | machine-shared daemon | rarely; stop the server first, never restart it mid-build | [`local-tools.md`](local-tools.md) § Compiler cache (opt-in wiring, `SCCACHE_*` knobs, the daemon discipline) |
| Cargo `target/` dirs | incremental Rust rebuilds | `kio-rs/target/`, `kio-rs/dist/target/`, `kio-rs/fuzz/target/`, `kio-repl-wasm/target/`, `ci/target/`, `ci/infra/*/target/` (including dedicated `target/kio-corpus-tools/` subtrees) | worktree-local unless explicitly linked elsewhere | [`clear-caches`](../skills/clear-caches/SKILL.md) default wipe removes paths, never follows cache symlinks | [`clear-caches`](../skills/clear-caches/SKILL.md) § What it clears; [`local-tools.md`](local-tools.md) § Scheduler-native Cargo serialization; [`local-ci.md`](local-ci.md) § Shared work, Cargo, and compiler admission |
| Lean proof imports | elaborated dependencies shared across proof runs | `target/verification/lean-cache/` or `LAKE_CACHE_DIR` | worktree-local by default, optionally shared | remove the default directory between proof runs for a cold build | [Verification](../../verification/README.md) |
| Compiler admission traces | diagnostic records of scheduling decisions | `scheduler/debug/compiler-admission/<run-token>/` in the primary [machine directory](scratchpad.md#ci-machines) or under the explicit scheduler root | named trial across worktrees | [retire finished trials](../skills/clear-scratchpad-output/SKILL.md), preserve queue state | [local performance](local-performance.md) |
| Cargo home | crate downloads and git checkouts | `~/.cargo/registry/`, `~/.cargo/git/` | machine-shared | not wiped by the skill; re-downloads if cleared by hand | [`clear-caches`](../skills/clear-caches/SKILL.md) § Scope |
| npm installs + tree-sitter build | JS tooling dependencies | `node_modules/` trees and `tools/tree-sitter-kio/build/` (worktree); `~/.npm` (machine download cache) | worktree-local trees; machine-shared `~/.npm` | trees: default wipe; `~/.npm`: left alone | [`clear-caches`](../skills/clear-caches/SKILL.md) § What it clears / § Scope |
| tree-sitter wasi-sdk | grammar WebAssembly compilation | `~/.cache/tree-sitter/wasi-sdk` | machine-shared | outside routine worktree clearing; download/reuse and cold-cache handling belong to the owner | [`local-tools.md`](local-tools.md#tree-sitter-webassembly-builds) |
| Target-language provisioning downloads | reuse of verified toolchain downloads and manager metadata | download-cache subtrees under `.toolchains/`, or the explicitly selected `KIO_TOOLCHAINS_ROOT` | native CI defaults to the primary checkout across linked worktrees; check the active store for each caller | outside the default cache wipe; distinguish downloads from installed compilers and wait for store users to be idle | [`local-tools.md`](local-tools.md#toolchains-on-path-selected-execution-environments); [`INSTALL.md`](../../INSTALL.md#tool-ownership-and-storage) |
| Worktree-pinned artifact cache | a `--cache-base`-pinned hermetic run | `.kio-cache/` at the checkout root | worktree-local | default wipe | [`clear-caches`](../skills/clear-caches/SKILL.md) § What it clears |
| Dynamic-Prime driver publication | cross-invocation reuse of immutable interpreter drivers | `.kio-cache/goldens/dyn-load-prime-driver/` | worktree-local | default `.kio-cache/` wipe | [Driver assembly and publication](../../ci/src/checks/cases/dynamic.rs) |
| Golden / POC `out/` trees | per-case build outputs (each may contain its own `out/.kio-cache/`) | `test-data/goldens/**/out/`, `test-data/poc/**/out/` | worktree-local | default wipe | [`clear-caches`](../skills/clear-caches/SKILL.md) § What it clears |
| Transient runner compiler caches and emission builds | per-run reuse | staging directory or temporary invocation root | run-local | automatic teardown, [clear-worktrees](../skills/clear-worktrees/SKILL.md) for abandoned output | [runner](../../ci/infra/kio-test-runner-rs/README.md) and [emissions](../../test-data/emissions/README.md) |
| WebAssembly build helpers | executable tools and libraries | `wasm-pack` tool store, including `WASM_PACK_CACHE` overrides | potentially shared across projects | exclude from cache wipes | [clear-unused-toolchains](../skills/clear-unused-toolchains/SKILL.md#locate-retained-tools) |
| Docker / BuildKit | container images and layer reuse | selected engine storage | engine-wide | targeted cleanup | [clear-container-resources](../skills/clear-container-resources/SKILL.md) |

Installed toolchain payloads are not caches, even when they share a project store
with download caches. The default cache wipe leaves `.toolchains/` and explicit
shared toolchain roots alone; reinstall through the shared provisioning owner
([`INSTALL.md`](../../INSTALL.md), [`local-tools.md`](local-tools.md) § Toolchain
provisioning policy). GitHub CI's Cargo caching (`Swatinem/rust-cache`) is
CI-managed rather than local cleanup state; see local-tools § Compiler cache.

Use [runner cache inspection](../../ci/README.md#inspect-shared-runner-caches)
to measure the shared artifacts before cleanup. Keep the inspector
and cold build check aligned with each cache-backed runner's
publication layout.

A [named host check](ci-development.md#run-a-named-host-golden) uses the
run-local `work/runners/<host>/<baseline>/<version>/` for runner builds.
A cold and warm comparison uses a separate `work/replay-<host>-<ordinal>/`
with fresh inputs and an empty cache for each selected tool version.
The runner removes it as soon as the comparison finishes.
[clear-worktrees](../skills/clear-worktrees/SKILL.md) covers interrupted
stages and these caches. The integrated harness keeps its shared cache.

Transient caches covered by the run-output procedure include the per-compile toolchain caches a test runner's compile writes (Go's `GOCACHE`, Haskell's Cabal configuration and store, and swiftc's clang module cache), and emission-case build outputs. The runner pins each toolchain cache under its staging tempdir and discards it with the tempdir — the runner-hygiene norm keeps that machine-shared write inside the runner's cache root rather than a compiler default like `~/.cache/go-build` or `~/.cache/clang/ModuleCache`. Each emission script likewise copies its immutable `workdir/` below the harness-provided `TMPDIR`, while the orchestrator pins `--cache-base` below its own temporary root; both disappear with the run and emissions do not use the shared runner artifact cache. The Go emission cases share Go’s compiler object cache only inside that invocation root. Direct scripts retain their native cache defaults. [`ci/src/checks/cases/hermeticity.rs`](../../ci/src/checks/cases/hermeticity.rs) checks for writes to redirected XDG cache locations outside the runner cache root; see [`ci/infra/kio-test-runner-rs/README.md`](../../ci/infra/kio-test-runner-rs/README.md) § Runner build cache and compiler wrappers and [`test-data/emissions/README.md`](../../test-data/emissions/README.md) § Running.

## Cleanup inventory

[Free disk space](../skills/free-disk-space/SKILL.md) selects procedures from
this table. For a specific request, go directly to the matching owner. Use
these same routes for local, VM, container and remote storage. A listed path
or a discovered skill grants no deletion authority.

| Resource | Procedure | Boundary |
| --- | --- | --- |
| Build, package, runner, proof and dependency caches, tool downloads | [clear-caches](../skills/clear-caches/SKILL.md) | Use the cache table above, including shared stores and exclusions. |
| Containers, image layers, build caches, volumes, VM disks and transferred work | [clear-container-resources](../skills/clear-container-resources/SKILL.md) | Identify the execution host, engine, run and other users. |
| Installed compiler, runtime, SDK and helper versions | [clear-unused-toolchains](../skills/clear-unused-toolchains/SKILL.md) | Check every consumer of the installation. |
| Retired worktrees, temporary builds, CI, audit and performance output | [clear-worktrees](../skills/clear-worktrees/SKILL.md) | Preserve recoverable history, active jobs, evidence and failed work. |
| Private scratchpad, including archived material | [clear-scratchpad-output](../skills/clear-scratchpad-output/SKILL.md) | Report archive sizes only unless specifically asked to clean there. |

## Registration

Trace what following a workflow leaves behind on success, failure and
interruption. Apply this to code, skills and all other agent guidance,
including examples, optional steps and delegated work. Follow existing
commands to their actual destinations on each machine. A change to
instructions alone can introduce new files or keep old ones longer.

Provide a documented cleanup command for retained disposable output from
a tool or workflow. Prefer the owning tool's command, with explicit scope
and a read-only preview. Link it from the corresponding `clear-*` procedure.
Cover generated files and installations as well as caches. If another
manager owns a resource, explain the boundary and the native operation.
Keep private scratchpad files under their separate procedure.

For each leftover, check that a linked `clear-*` procedure explains how
to identify it, what to preserve and when to remove it. Include small
files that accumulate across runs. If the workflow removes its own scratch,
verify that on early exits too. Keep evidence and user work protected.
Register every cache regardless of size in the cache table and account
for it in `clear-caches`, even if excluded or delegated. Cover every
substantial disk user and any other retained scratch in the inventory.
Extend an existing owner for a shared lifecycle. For distinct safeguards,
create a focused, callable `clear-*` skill and register it here in the same
change. Include measurement, users, prerequisites, safe removal, approval
boundaries and verification. Update callers and audits on rename or retirement.

For backend, installer, pin, SDK, manager or runner changes, follow direct
and delegated downloads, tool defaults outside the checkout, redirected
stores, temporary output and installed versions on each affected platform.
Check [installation history](scratchpad.md#ci-machines). Record deliberate
exclusions and their owners.

When adding or revising a `clear-*` skill, decide whether another agent
can safely identify leftovers from the files alone. If context is needed,
tell the producing workflow what to record and where. Have the cleanup
skill consult and update that record. Specify how to proceed if notes are
missing or stale. Verify ownership and use independently before removal.

When later cleanup would require context, leave a
[private cleanup note](scratchpad.md#cleanup-notes) as the resource is
created or retained. Update the note on handoff or cleanup.

During ordinary development and CI, flag uncovered storage to the maintainer
even without a cleanup request. Give the producer, location, approximate
size if known, evidence of Kio ownership, uncertain shared use and recovery
needs. Propose extending an owner or registering a new procedure. Using a
shared cache does not establish ownership of its other entries.

## Disk pressure

When a build dies with `ENOSPC` / `EDQUOT`, inspect the failing filesystem before
clearing anything. A full temporary filesystem may need a roomier `TMPDIR`;
checkout-disk pressure does not by itself justify wiping useful warm caches.
Follow [`local-performance.md` § Disk headroom](local-performance.md#disk-headroom)
to distinguish retired worktrees, retained investigation artifacts and cache
growth, then use [`clear-caches`](../skills/clear-caches/SKILL.md) for the selected
cache scope. The blast-radius column is the safety rule: never clear a
machine-shared or daemon-wide root as routine hygiene.
