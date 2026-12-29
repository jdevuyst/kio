# Cleanup

Use [free-disk-space](../skills/free-disk-space/SKILL.md) to inspect disk
use or reclaim space. Carry the caller's goal, exclusions and permission
limits through every operation. An inventory entry is never permission to
delete. Use the actual command preview on the machine that owns the files.
Locations below identify producers and defaults. Overrides and mounts can
change the scope.

## Cleanup inventory

Start with the procedure that matches the request. Follow the tables below
to the owning command. Check the [exclusions](#exclusions) before removal.

| Resource | Procedure | Check before acting |
| --- | --- | --- |
| Builds, caches, fixture outputs and downloads | [Caches and generated output](../skills/free-disk-space/SKILL.md#caches-and-generated-output) | Other consumers, offline use and the selected checkout |
| Installed compilers, runtimes, SDKs and helpers | [Installed tools](../skills/free-disk-space/SKILL.md#installed-tools) | Actual use, pending work and reinstall costs |
| Retired worktrees and temporary CI output | [Worktrees and run output](../skills/free-disk-space/SKILL.md#worktrees-and-run-output) | Unpublished work, interrupted runs and recovery paths |
| Containers, images, build caches, volumes and VM disks | [Containers and VMs](../skills/free-disk-space/SKILL.md#containers-and-vms) | Engine host, owners, mounts and results |
| Private notes and retained run output | [Private output](../skills/free-disk-space/SKILL.md#private-output) | Holds, unique evidence and references |

### Packages

Start with `kio cache info` or the relevant `kio clean` preview in the package.
Treat generated files as deliverables unless their removal is in scope.

| Producer and location | Owner | What to protect |
| --- | --- | --- |
| Code and documentation in configured output directories | [`kio clean build` and `kio clean doc`](../../docs/guides/pkg.md#removing-generated-files) | Edits, backups and committed files inside selected outputs can be lost |
| Package checks, typed modules, equivalence, IR, emitted code, artifacts and documentation snippets in the configured package cache | [`kio cache gc pkg` or `kio cache clear pkg`](../../specs/cli.md#kio-cache-subcommand) | Shared roots, unrelated or unrecognized files |
| Materialized dependency copies in the package | [`kio clean dep`](../../specs/cli.md#kio-clean-dep) | Declarations, locks, edits and tracked sources |
| Git downloads and license catalog in the per-user dependency store | [`kio cache info dep` and selected `gc` or `clear` operations](../../specs/cli.md#kio-cache-info) | Other projects and the last offline copy |
| Saved-file sessions opened with `--linger` | The process expires after the [idle timeout](../../specs/cli.md#saved-file-sessions). It releases memory and removes its socket and lock. The next owner reclaims an interrupted session's endpoint. | Leave live sessions, settings and REPL history alone. Never clear the socket directory wholesale. |
| Installed project integrations | [`kio setup --remove`](../../specs/cli.md#kio-setup) | Local edits and unrelated configuration. Keep the repository and license |

### Checkout and shared stores

Start with [`kio-ci clean`](../../ci/README.md#clean-a-checkout).
Distinguish this checkout from neighboring worktrees and shared stores.

| Producer and location | Owner | Scope and exceptions |
| --- | --- | --- |
| Cargo profiles under `target/` for the compiler, fuzzing, proof drivers, WebAssembly, CI and its workspaces, the CI compiler builds and [comparison receipt](../../ci/README.md#verify-an-unpacked-release-binary) under `kio-rs/target/kio-corpus-tools/` and the generated compiler manual | [`kio-ci clean build`](../../ci/README.md#clean-a-checkout) | Checkout only. Preserve the launcher, custom targets and distribution output |
| Local `node_modules/`, tree-sitter builds, editor assets and test editors, website staging, WebAssembly and VitePress output | [`kio-ci clean build`](../../ci/README.md#clean-a-checkout) | Project installations and generated output only |
| Lean proof imports under `target/verification/lean-cache/` | [`kio-ci clean build`](../../ci/README.md#clean-a-checkout) | Check [`LAKE_CACHE_DIR`](../../verification/README.md) overrides separately |
| Published dynamic loading drivers under `.kio-cache/goldens/dyn-load-prime-driver/` | [`kio-ci clean build`](../../ci/README.md#clean-a-checkout) | [Published files](../../ci/src/checks/cases/dynamic.rs) only |
| Golden, documentation and POC fixture packages | [`kio-ci clean cases` or `kio-ci cache clear cases`](../../ci/README.md#clean-a-checkout) | Preserve fixture inputs, tracked files and outputs with uncertain ownership |
| Runner artifacts under the user's Kio cache or a run's `--cache-base` | [`kio-ci cache info` and runner `gc` or `clear`](../../ci/README.md#reclaim-runner-artifacts) | Shared across worktrees by default. Match suite, backend and overrides. Check [runner ownership](local-tools.md#test-runner-artifact-cache) |
| Tool downloads in `.toolchains/` or `KIO_TOOLCHAINS_ROOT`, and VS Code Server archives under the user's `kio/devcontainer/` cache | [`kio-ci cache info downloads` and `kio-ci cache clear downloads`](../../ci/README.md#clearing-shared-downloads) | Shared across checkouts. Preserve installed versions, catalogs used for offline removal, locks and active downloads |
| Installed tools and delegated installations in the [project tool store](../../INSTALL.md#tool-ownership-and-storage) | [`kio-ci toolchain list --installed` and `kio-ci toolchain uninstall`](../../ci/README.md#removing-installed-tools) | Account for external helpers, retained older layouts and manager data separately |

### Runs and infrastructure

| Producer and location | Owner | Scope and exceptions |
| --- | --- | --- |
| Private CI launchers, case copies, typed modules, scripts, named host builds, release verification packages, cold comparisons and transient emissions under the [run directory](scratchpad.md#ci-machines) | Automatic teardown, [Worktrees and run output](../skills/free-disk-space/SKILL.md#worktrees-and-run-output) after interruption | Per-run temporary files include Go `GOCACHE`, Cabal and Swift module caches. Emissions use temporary copies and never populate the shared runner artifact cache |
| Timing history in `scheduling/` and named compiler admission traces under `scheduler/debug/` | [History expiry](ci-development.md#scheduling-history) and [Private output](../skills/free-disk-space/SKILL.md#private-output) | History belongs to the checkout. The [live scheduler](../../ci/README.md#scheduling-history) is shared across worktrees |
| [Browser checks](local-tools.md#website-browser-tasks) in the system temporary directory (`website-browser.*`) or a requested output directory | Successful checks remove their temporary directory. Keep requested captures and failure diagnostics. | Check for interrupted browser processes before [retiring run output](../skills/free-disk-space/SKILL.md#worktrees-and-run-output). |
| Website tests in the system temporary directory (`website-history-fixture.*`, `website-history-output.*`, `website-source-pages.*`, `website-handbook.*`, `website-cargo-test.*`, `reader-pages.*`) | Each test removes its own files. The history fixture owns its temporary repository and site, including during setup. | [Check interrupted runs](../skills/free-disk-space/SKILL.md#worktrees-and-run-output) and preserve the checkout’s `node_modules` linked from the site. |
| Retained logs, failed cases and instrumented audit builds in `scratchpad/ci/`, `scratchpad/reports/` or earlier `target/reports/` runs | [Private output](../skills/free-disk-space/SKILL.md#private-output) | Keep findings, profiles, unique or incomplete results and evidence needed for diagnosis |
| [Documentation timing fixture](../../test-data/kiodoc-cases/stress-parallel/README.md) and [POC audit](../skills/audit-corpus/SKILL.md) helpers | Run in a temporary directory with automatic teardown | If interrupted, inspect the recorded temporary directory and remove only the generated package and helper binaries |
| [Generator tests](../../ci/infra/kio-gen-rs/tests/determinism.rs) in temporary `kio-gen-determinism-*` directories | The test removes its directory on exit. | [Check interrupted runs](../skills/free-disk-space/SKILL.md#worktrees-and-run-output) separately from user-selected output. |
| Registered checkouts and temporary copies | [`git worktree remove`](../skills/free-disk-space/SKILL.md#worktrees-and-run-output) | Preserve uncommitted or unpublished work, detached tips and [recovery copies](scratchpad.md#temporary-recovery-copies) still needed |
| Local or SSH containers, images, volumes, BuildKit caches, transfers and VM disks | [Engine and VM commands](../skills/free-disk-space/SKILL.md#containers-and-vms) on the execution host | Preserve mounted data, independent users and the only copy of results |

## Exclusions

Keep these outside routine cleanup. Record the owner, retained size and next
safe action when a request reaches one of these boundaries.

- **Private files.** Never include scratchpad in a tool cleanup command.
  Keep `scratchpad/orphaned/` report-only unless the maintainer specifically
  requests removal there. Preserve notes, issue material, blog and proof
  evidence, records of failed runs and active scheduler state.
- **User and release output.** Preserve sources, signatures, release bundles,
  selected export destinations, saved failures and unknown files.
  Handle `kio-rs/dist/target/` through [distribution builds](../skills/free-disk-space/SKILL.md#distribution-builds).
- **Personal or external stores.** Inspect Cargo and npm homes, Git stores,
  [Maven and SwiftPM caches](../skills/free-disk-space/SKILL.md#caches-and-generated-output),
  [sccache](local-tools.md#sccache-compiler-wrapper), the
  [tree-sitter WASI SDK](local-tools.md#tree-sitter-webassembly-builds) and
  [wasm-pack tools](../skills/free-disk-space/SKILL.md#locate-retained-tools)
  separately. Executables and SDKs can live in cache directories.
- **Hosted state.** [GitHub Actions caches](ci-development.md#cache-hosted-builds),
  workflow logs, artifacts and registries use their own retention and
  authorization rules.

## Registration

When code, a skill or other guidance creates, moves, renames or retains
files, update this index and the owning command, documentation and tests
together. Include successful, failed and interrupted runs, tiny files that
accumulate, delegated tools, optional examples, remote machines and new
exemptions. Register every cache, including automatic and external ones.
Check what following the instructions actually writes.

- Identify the producer, location, scope, owner and what must survive.
  For disposable output outside private notes, provide a documented,
  scoped user command and a read-only preview. Link to the owner.
  For automatic teardown, name the interruption procedure. For exemptions,
  record the reason and who can handle them.
- Keep path discovery, selection and deletion in the owning tool.
  Update the relevant [free-disk-space](../skills/free-disk-space/SKILL.md)
  section for decisions the tool cannot make. Add a section for distinct
  safeguards. Update links, audit probes and callers when moving or retiring
  a resource. Keep the inventory here.
- For changes to backends, SDKs, managers, pins or runners, follow direct
  and delegated installs, downloads and overrides on each platform. Check
  [machine records](scratchpad.md#ci-machines) and measure the actual paths.
- If recovery or future cleanup needs context, have the producer leave a
  [cleanup note](scratchpad.md#cleanup-notes) at creation or retention.
  Record the purpose and review trigger. Update it on handoff or removal.
  Verify ownership independently when notes are stale or missing.

Report uncovered storage during ordinary work. Identify the producer,
location, approximate size, evidence of ownership, consumers and recovery
cost. Fix missing registration and guidance alongside the producer.

## Disk pressure

When a build dies with `ENOSPC` / `EDQUOT`, inspect the failing filesystem before
clearing anything. A full temporary filesystem may need a roomier `TMPDIR`;
checkout-disk pressure does not by itself justify wiping useful warm caches.
Follow [`local-performance.md` § Disk headroom](local-performance.md#disk-headroom)
to distinguish retired worktrees, retained investigation artifacts and cache
growth, then use [`free-disk-space`](../skills/free-disk-space/SKILL.md#caches-and-generated-output) for the selected
cache scope. Never clear a
machine-shared or daemon-wide root as routine hygiene.
