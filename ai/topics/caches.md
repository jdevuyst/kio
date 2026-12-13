# Caches

Pointer: read when reasoning about build/test caches or under disk pressure. This page is a **routing index** — every cache in the dev loop, what it accelerates, where it lives, and its blast radius — and it routes to the owning doc for mechanics. Nothing here is canonical: if a row and its owning doc disagree, the owning doc wins (fix the row).

| Cache | Accelerates | Location | Blast radius | Clearing | Mechanics live in |
| --- | --- | --- | --- | --- | --- |
| Kio semantic build caches (package-check, typed-module, equiv, enriched-IR, emit/artifact, Kiodoc snippet) | warm `kio check` / `build` / `test` / `doc` | `out/.kio-cache/` per package workdir (`kio cache path pkg` prints it) | worktree-local | `kio cache clear pkg` at the package root; `kio cache gc pkg` sweeps; `--no-cache` bypasses per run | [`specs/cli.md`](../../specs/cli.md) § `kio cache <subcommand>` (user contract); [`local-ci.md`](local-ci.md) § Kio-semantic caches (keying, CI isolation); [`implementation.md`](implementation.md) § Compiler performance architecture (layer inventory) |
| Shared Git downloads | dependencies and license templates | [per-user Git store](#shared-git-downloads) | per user | selected mirrors only | [CLI](../../specs/cli.md#kio-cache-clear) |
| Test-runner artifact cache | compiled per-golden binaries, reused across runs and sibling worktrees | `$XDG_CACHE_HOME/kio/<suite>/<target>/`, else `~/.cache/kio/…` | machine-shared | rarely — [`clear-caches`](../skills/clear-caches/SKILL.md) § Shared test-runner artifact cache is the deliberate separate step; `KIO_TEST_RUNNER_BUILD_CACHE_SIZE` bounds it, `--cache-base` pins a run worktree-local | [`ci/infra/kio-test-runner-rs/README.md`](../../ci/infra/kio-test-runner-rs/README.md) § Runner build cache and compiler wrappers; [`local-tools.md`](local-tools.md) § Compiler cache; user-facing note in [`INSTALL.md`](../../INSTALL.md) § Caches |
| sccache | object-level `rustc` caching (Cargo builds and the Rust runner's artifact-cache misses) | `~/.cache/sccache` (or `$XDG_CACHE_HOME/sccache`) | machine-shared daemon | rarely; stop the server first, never restart it mid-build | [`local-tools.md`](local-tools.md) § Compiler cache (opt-in wiring, `SCCACHE_*` knobs, the daemon discipline) |
| Cargo `target/` dirs | incremental Rust rebuilds | `kio-rs/target/`, `kio-rs/fuzz/target/`, `kio-repl-wasm/target/`, `ci/infra/*/target/` (including dedicated `target/kio-corpus-tools/` subtrees) | worktree-local unless explicitly linked elsewhere | [`clear-caches`](../skills/clear-caches/SKILL.md) default wipe removes paths, never follows cache symlinks | [`clear-caches`](../skills/clear-caches/SKILL.md) § What it clears; [`local-tools.md`](local-tools.md) § Scheduler-native Cargo serialization; [`local-ci.md`](local-ci.md) § Shared work, Cargo, and compiler admission |
| Lean proof imports | elaborated dependencies shared across proof runs | `target/verification/lean-cache/` or `LAKE_CACHE_DIR` | worktree-local by default, optionally shared | remove the default directory between proof runs for a cold build | [Verification](../../verification/README.md) |
| CI scheduler bootstrap | one keyed build of the scheduler before CI fan-out | `<git-common-dir>/kio-ci-scheduler/{bin,target}/<key>/` | repository-shared across sibling worktrees | rarely; [`clear-caches`](../skills/clear-caches/SKILL.md) § Shared scheduler bootstrap cache is the deliberate separate step | [`local-ci.md`](local-ci.md) § Shared work, Cargo, and compiler admission |
| Cargo home | crate downloads and git checkouts | `~/.cargo/registry/`, `~/.cargo/git/` | machine-shared | not wiped by the skill; re-downloads if cleared by hand | [`clear-caches`](../skills/clear-caches/SKILL.md) § Scope |
| npm installs + tree-sitter build | JS tooling dependencies | `node_modules/` trees and `tools/tree-sitter-kio/build/` (worktree); `~/.npm` (machine download cache) | worktree-local trees; machine-shared `~/.npm` | trees: default wipe; `~/.npm`: left alone | [`clear-caches`](../skills/clear-caches/SKILL.md) § What it clears / § Scope |
| tree-sitter wasi-sdk | grammar WebAssembly compilation | `~/.cache/tree-sitter/wasi-sdk` | machine-shared | outside routine worktree clearing; download/reuse and cold-cache handling belong to the owner | [`local-tools.md`](local-tools.md#tree-sitter-webassembly-builds) |
| Target-language provisioning downloads | reuse of verified toolchain downloads and manager metadata | download-cache subtrees under `.toolchains/`, or the explicitly selected `KIO_TOOLCHAINS_ROOT` | checkout-local by default; shared when explicitly configured | outside the default cache wipe; distinguish downloads from installed compilers and wait for store users to be idle | [`local-tools.md`](local-tools.md#toolchains-on-path-selected-execution-environments); [`INSTALL.md`](../../INSTALL.md#tool-ownership-and-storage) |
| Worktree-pinned artifact cache | a `--cache-base`-pinned hermetic run | `.kio-cache/` at the checkout root | worktree-local | default wipe | [`clear-caches`](../skills/clear-caches/SKILL.md) § What it clears |
| Dynamic-Prime driver publication | cross-invocation reuse of immutable interpreter drivers | `.kio-cache/goldens/dyn-load-prime-driver/` | worktree-local | default `.kio-cache/` wipe | [`ci/infra/kio-test-runner-rs/dyn-load-prime-driver/README.md`](../../ci/infra/kio-test-runner-rs/dyn-load-prime-driver/README.md) |
| Golden / POC `out/` trees | per-case build outputs (each may contain its own `out/.kio-cache/`) | `test-data/goldens/**/out/`, `test-data/poc/**/out/` | worktree-local | default wipe | [`clear-caches`](../skills/clear-caches/SKILL.md) § What it clears |
| Docker / BuildKit | devcontainer image and layer reuse | the Docker daemon's storage root | daemon-wide | separate deliberate step | [`clear-caches`](../skills/clear-caches/SKILL.md) § Docker / BuildKit cache; [`local-tools.md`](local-tools.md) § Dev container Docker builds |

Installed toolchain payloads are not caches, even when they share a project store
with download caches. The default cache wipe leaves `.toolchains/` and explicit
shared toolchain roots alone; reinstall through the shared provisioning owner
([`INSTALL.md`](../../INSTALL.md), [`local-tools.md`](local-tools.md) § Toolchain
provisioning policy). GitHub CI's Cargo caching (`Swatinem/rust-cache`) is
CI-managed rather than local cleanup state; see local-tools § Compiler cache.

Not persistent dev-loop caches, so they get no row above: the per-compile toolchain caches a test runner's compile writes (Go's `GOCACHE`, Haskell's Cabal configuration and store, and swiftc's clang module cache), and emission-case build outputs. The runner pins each toolchain cache under its staging tempdir and discards it with the tempdir — the runner-hygiene norm keeps that machine-shared write inside the runner's cache root rather than a compiler default like `~/.cache/go-build` or `~/.cache/clang/ModuleCache`. Each emission script likewise copies its immutable `workdir/` below the harness-provided `TMPDIR`, while the orchestrator pins `--cache-base` below its own temporary root; both disappear with the run and emissions do not use the shared runner artifact cache. The Go emission cases share Go’s compiler object cache only inside that invocation root. Direct scripts retain their native cache defaults. [`ci/checks/orchestrators/runner-cache-hermeticity.sh`](../../ci/checks/orchestrators/runner-cache-hermeticity.sh) checks for writes to redirected XDG cache locations outside the runner cache root; see [`ci/infra/kio-test-runner-rs/README.md`](../../ci/infra/kio-test-runner-rs/README.md) § Runner build cache and compiler wrappers and [`test-data/emissions/README.md`](../../test-data/emissions/README.md) § Running.

## Shared Git downloads

Git dependencies and the Choose a License catalog use the per-user
`git-deps` store under `KIO_CACHE_HOME`, `XDG_CACHE_HOME/kio` or
`HOME/.cache/kio`. Keep this separate from worktree cleanup. A mirror
may serve several projects. To inspect one, use `kio cache path dep/repo/<id>`.
Use `kio cache info dep` to see which repositories and checkouts are
shared. Preview collection with `kio cache gc dep --dry-run`. Treat
both age and size collection as potential loss of offline data.
Only clear a selected mirror with authority to lose its offline contents.
The license list prints its specific selector. Preserve unrelated mirrors,
checkouts and project files. Use an isolated store for tests and audits.

## Disk pressure

When a build dies with `ENOSPC` / `EDQUOT`, inspect the failing filesystem before
clearing anything. A full temporary filesystem may need a roomier `TMPDIR`;
checkout-disk pressure does not by itself justify wiping useful warm caches.
Follow [`local-performance.md` § Disk headroom](local-performance.md#disk-headroom)
to distinguish retired worktrees, retained investigation artifacts and cache
growth, then use [`clear-caches`](../skills/clear-caches/SKILL.md) for the selected
cache scope. The blast-radius column is the safety rule: never clear a
machine-shared or daemon-wide root as routine hygiene.
