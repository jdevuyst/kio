# Local tools

Pointer: read when setting up the local development environment, troubleshooting tool versions, or checking local tool availability.

This page covers third-party tools and repository-script mechanics. It does not choose which checks to run or how to optimize a local work session; see [`local-ci.md`](local-ci.md) for Kio's check infrastructure and [`local-performance.md`](local-performance.md) for local performance tradeoffs.

For internal probes, Kio uses `KIO_DEBUG_...`, `kio debug ...`, or `--debug-...` surfaces. See [`local-performance.md`](local-performance.md) § Debug probes. The public `check --timings` reports belong to the [CLI contract](../../specs/cli.md).

## Script portability

Shared shell paths target the supported GNU/Linux and BSD/macOS environments; commands used by the Windows job must work under that job's declared shell, tools, path, and process semantics. Prefer POSIX `sh` and standardized utility syntax. Treat `/proc`, pidfd, GNU-only options, and util-linux-only behavior as platform-specific. Do not introduce or deepen such a dependency in a shared path; isolate a necessary mechanism behind capability detection and equivalent behavior, or keep a genuinely platform-specific check explicitly scoped at both script and caller. A Linux-only caller does not by itself narrow a shared script's contract.

Use `ci/bootstrap.sh` on Linux and macOS and `ci/bootstrap.ps1` on Windows.
Both build the native launcher. Run custom corpus scripts through the
embedded Brush interpreter on every host. Shell syntax support alone
does not supply external programs. Verify the utilities, paths and
process semantics used on each platform. See [CI development](ci-development.md).

For each changed script, review its actual callers, state applicable platforms, and provide focused evidence there. ShellCheck verifies shell syntax, not the portability of external utilities. Existing non-portable paths remain repair work rather than authority for more platform-specific machinery.

The image and editor hooks in `.devcontainer/` use `--minimal` for Node.js,
TypeScript, Rust and build helpers. Add Python and its type checkers,
Firefox and the proof tools with `--core` before a standard gate. A profile
controls installation. The selected checks determine what each run needs.
The container and hosted CI use the shared provisioning owner described below.
Exact tool requests remain in the project mise configuration and locks; optional Cargo-backed
audit/report tools use [`.mise/config.optional.toml`](../../.mise/config.optional.toml) so they
stay out of the default active environment.

Three audiences consume the same image:

- **Local VS Code** — "Reopen in Container" against `.devcontainer/devcontainer.json`.
- **GitHub Codespaces** — opens a prebuilt environment when the prebuild snapshot is current; the prebuild trigger lives in the Codespaces UI, with the source-of-truth values mirrored in [`.devcontainer/README.md`](../../.devcontainer/README.md).
- **Pages build** — standalone [`.github/workflows/pages.yml`](../../.github/workflows/pages.yml) uses `ghcr.io/jdevuyst/kio-devcontainer:latest`; release preparation instead uses [`.github/workflows/build-release-site.yml`](../../.github/workflows/build-release-site.yml) with the exact accepted image digest, retaining the built site for deployment. Release publication and monthly/manual [`.github/workflows/devcontainer-publish.yml`](../../.github/workflows/devcontainer-publish.yml) share candidate-image acceptance before promotion. The Linux test gate in [`.github/workflows/ci.yml`](../../.github/workflows/ci.yml) instead installs core tools and the complete eight-backend sampling pool directly on its hosted runner through `kio-ci toolchain`. Native portability jobs consume the same pin and provisioning owners for their declared language sets.

Tool-version changes update their native mise configuration/locks or delegated
manager manifest under `tools/toolchains/`, never copied workflow constants.
Dependency upgrades follow [`upgrade-deps`](../skills/upgrade-deps/SKILL.md);
compatibility endpoint refreshes follow their separate maintenance owner.

## Website browser tasks

The core mise tool `http:kio-firefox` installs one pinned Playwright Firefox
revision on Linux x64/arm64, macOS x64/arm64, and Windows x64. Its native ZIP
archives and SHA256 checksums live in `.mise/config.toml`/`.mise/mise.lock`; the matching
`playwright-core` driver is pinned in `website/package.json`. Update that pair
together. There is no separate browser cache installer or system browser lookup.
To build the launcher on Linux or macOS, use `sh ci/bootstrap.sh`.
On Windows, run `.\ci\bootstrap.ps1` in PowerShell.
This installs the pinned Rust environment when needed. Preview with
`--help` and use `KIO_TOOLCHAINS_ROOT` for a separate absolute store.
The default store belongs to the primary checkout. Compile the launcher
in the invoking checkout. Keep the [bootstrap checks](../skills/audit-install/SKILL.md)
aligned with changes to provisioning.

See [`INSTALL.md`](../../INSTALL.md) for runtime floors and the mise-bootstrap
Linux library helper; macOS and Windows need no extra browser install step.

After the website is built, `cd website && npm run browser:smoke` reuses its
dist directory and exercises worker startup, WebAssembly loading, keyboard
editing, completion, live feedback and recovery after worker failures. `npm run browser:capture -- --output NEW_DIRECTORY --page
/kio/docs/guides/repl.html` captures desktop/narrow rendered viewports through
the same launcher. `--dist DIRECTORY` selects another existing build;
`--full-page` captures the document beyond the viewport. Inspect the resulting
images for the changed content and surrounding layout; producing them is not
a visual review. CI runs the automated smoke, not an agent visual review.

Runs inherit `TMPDIR`, use a fresh owned profile and localhost preview server,
and clean them on exit. Failures retain a bounded diagnostic report and rendered
screenshot under the reported temporary directory. Operational waits are
state-based and bounded; there is no elapsed-time performance assertion or
whole-test retry. Firefox uses upstream Playwright automation defaults, including
disabled cross-process iframes, while its OS content sandbox remains enabled.
If launch fails, report the setup error and repair the supported runtime;
never add a sandbox opt-out or turn a missing browser into a skipped gate.

`npm run browser:history` builds a private tiny Git-backed documentation fixture
once and checks its static output plus real rendered version navigation through
the same browser launcher. It compiles no Rust/WASM. For static-only focused
iteration, `npm run check:history-site` runs that fixture without a browser.

## Dev container Docker builds

`devcontainer.json` pulls the published GHCR image; it does not build the local Dockerfile. To test the Dockerfile itself, reproduce the publish workflow's build-context pre-step first: build `tools/vscode-kio/kio.vsix`, copy it to `.devcontainer/kio.vsix`, then run `docker buildx build` against `.devcontainer/Dockerfile`. Remove `.devcontainer/kio.vsix` after the build so the checkout stays clean.

```sh
cd tools/vscode-kio
npm ci --no-fund --no-audit
npm run package
cd ../..
cp tools/vscode-kio/kio.vsix .devcontainer/kio.vsix

docker buildx build --platform linux/amd64 --progress=plain --load \
  -f .devcontainer/Dockerfile \
  -t kio-devcontainer-local:test .

rm -f .devcontainer/kio.vsix
```

The Docker build mounts the CI inputs allowed by
[Dockerfile.dockerignore](../../.devcontainer/Dockerfile.dockerignore)
without a Git directory. Check the filtered inputs when a launcher
dependency changes. The build keeps the `--minimal` tool store and exports,
and discards the launcher's build tree. Mounted checkouts bootstrap
their own launcher and reconcile the image tools with the current pins.

The publish workflow builds both `linux/amd64` and `linux/arm64` with QEMU; a local smoke test may target only the host architecture unless the change specifically needs the emulated architecture path.

Published composition acceptance is a separate release-only check:
[`accept-container`](../../ci/src/bin/accept-container/main.rs).
Its official `npm:@devcontainers/cli` pin belongs to the optional mise
environment, outside the default tool pool. Run it with an immutable
published image and cached official editor/server distributions as
described in [`.devcontainer/README.md`](../../.devcontainer/README.md#published-image-acceptance).
It tests the baked VSIX rather than an extension rebuilt from source;
the ordinary lifecycle/editor orchestrators retain their distinct
source-build checks. Reserve a cold-build resource slot and retain the
receipt's explicit architecture and integration gaps.

Docker image and BuildKit state is daemon-wide, not worktree-local. Inspect it before and after a devcontainer build with:

```sh
docker system df
docker image ls 'kio-devcontainer-local'
```

Use [container cleanup](../skills/free-disk-space/SKILL.md#containers-and-vms) for run-owned state and superseded images. Keep daemon-wide data outside ordinary worktree cleanup.

## Toolchain provisioning policy

Apply [storage registration](cleanup.md#registration) to toolchain changes, including delegated caches and installed versions.

The Linux profile requires all eight pinned backends. By default it
samples one applicable implementation per case. Use `--all-impls`
to change that count. Local discovery can use compatible tools on
PATH or in mise. It cannot establish that a pinned environment works.

### Ownership and installation

Run `kio-ci toolchain plan --core` to inspect ordinary development
setup and `kio-ci toolchain install --core` to install it. On Linux
and macOS this includes Node.js, TypeScript, Python, Rust, Lean, Lake,
Verus and general helpers. Windows selects Rust. Use `--supported-set` to select the
supported development languages or `--portability-set` to reproduce
the native compiler jobs. Use explicit names for a subset.

Check [the supported sets](../../INSTALL.md#install-the-core-development-environment)
before assuming a host can run the full suite. A best-effort route
may fail, including Python for core helpers on macOS. For the pinned
test pool, inspect `kio-ci toolchain plan --supported-set --for-tests`
and use the same selection with `install`. The ordinary development
selection alone can omit earlier versions exercised by the tests.

General runtimes, package managers, linters, formatters, and helper CLIs start
from tracked mise configuration. Target-language toolchains use mise directly
where suitable and bounded ecosystem-manager handlers where needed. Exact
requests and route-specific download identities belong to `.mise/config.toml`/`.mise/mise.lock`, native
`.mise/config.<environment>.toml`/lock overlays, and the delegated manifests under
`tools/toolchains/`. `development` selects the base configuration. The shared
`kio-ci toolchain` owner maps languages and implementation selectors to
dependencies; its handlers own setup and verification. Do not introduce another
language/version table in a facade, workflow, or documentation.

Declare each required managed tool through this same owner, including tools
used only by a single check. Keep installation out of test drivers. Offer the
verified install request before scheduling work, with explicit consent in a
terminal and a printable recovery command for declined or unattended runs.

`tools/toolchains/mise.version` and `mise.sha256` pin and verify the provisioning
bootstrap. `rustup.toml` owns the exact Rustup bootstrap; the mise Rust request
owns compiler version/options. `ghcup.toml` owns exact child GHC and cabal-install requests plus a
commit-pinned, checksummed upstream metadata document; mise owns GHCup itself.
Pinning a manager alone is insufficient. Native SDKs and system libraries are
explicit external prerequisites, with the same selected compiler version locally
and in GitHub jobs. Do not silently substitute an ambient compiler or download a
different version because a platform route fails.

Swift archive selection and Linux signature verification follow the
[native-route exception in INSTALL.md](../../INSTALL.md#tool-ownership-and-storage).

Use Rust for repository automation, Lean for proof computations and small
portable scripts for launching tools. For general auxiliary tools, choose
native executables or Node.js programs. Trace dependencies through setup,
first use and ordinary execution. A native launcher can still need an
interpreter. Document any additional runtime and its purpose before adding
it. Language-specific tests and tooling use the language they exercise.
For example, Python clients, AST checks and mypy belong with Python support.

Mise can delegate to a package manager it installs. Pin the name, version
and installation route in mise configuration and locks. Examples include
`cargo:*` for Rust programs, `npm:*` for Node.js and `pipx:mypy` for Python.
Do not add direct `cargo install`, `npm install -g` or `pipx install` steps
to the Dockerfile, CI or setup docs.

Prefer maintained binary routes and ordinary mise tools before adding glue.
Delegation uses a bounded upstream-manager handler, not arbitrary executable
recipes in a data manifest. When distro shared libraries are needed, route them
through `mise bootstrap packages apply` with explicit manager-qualified specs
such as `apt:libgmp-dev`; privileged system-package work remains visible.

Source builds are visible cost, not the default. An intentional source-building
route needs an explicit reason and tracked mechanism/pins. Optional Cargo-backed
report/audit tools may compile from source; `.mise/config.optional.toml` owns their
versions. Select just the helpers you need, for example
`kio-ci toolchain install rust --helpers=cargo:cargo-audit`.
Optional tools stay out of ordinary core setup.

Intel Macs need a source build of `ryl` because the pinned release has no
binary for them. Keep one version in the base mise configuration and lock
under `github:owenlamont/ryl`. The [snapshot](../../ci/src/toolchain/snapshot.rs)
derives the Intel Mac `cargo:ryl` request and lock from it. The build uses
the selected Rust toolchain and the crate's lockfile. It omits default
features because the workflow check uses only the offline CLI.

Core includes Python for the Python backend and its type checkers.
The minimal environment can build Kio and run the common runner tests
without an interpreter.
Its development pin can differ from a generation baseline's floor.
Use `kio-ci exec --toolchain=python -- python3 --version` to check
the interpreter. On Windows use `python` in place of `python3`.

When a tool needs GitHub release metadata, use its locked route where possible.
CI supplies a token explicitly when needed. Docker builds do not inherit one;
pass it as a BuildKit secret and expose it only for that install command as
`MISE_GITHUB_TOKEN`.

If an explicitly requested supported route fails, report the setup failure.
Do not narrow a requested implementation set to installed tools, silently skip
it, or use `continue-on-error`. Best-effort native requests remain visible gaps,
not conformance evidence. A deliberate platform coverage change follows the
ordinary contract/scope gates.

Homebrew, Scoop, Chocolatey, and OS package managers bootstrap mise or explicit
OS/SDK prerequisites; they do not silently replace tracked toolchain routes.

## Toolchains on PATH: selected execution environments

The [optional mise hook](../../INSTALL.md#checkout-commands-in-your-terminal)
selects checkout commands in a trusted interactive shell. Use explicit
paths in automation. The dev container activates its verified tools and
checkout debug directories directly. Keep the editor's compiler and the
interactive commands aligned without changing account profiles.

By default linked worktrees use the main worktree's `.toolchains/`
for mise languages (`mise/data/`), helpers (`mise/helpers/`) and the child
Rustup, Cargo and GHCup stores. An explicit `KIO_GENERAL_MISE_DATA_DIR`
selects a separate absolute helper path. Set `KIO_TOOLCHAINS_ROOT`
to an absolute path to select another store. Use the same setting
for installation, verification and execution. Confirm the root shown
by [tool inspection](ci-development.md#inspect-the-tool-store).
Setup writers serialize within that store. Remove or change it only while its
users are idle; no automatic cleanup policy makes active compilers safe to delete.
The store contains installed payloads and regenerable download caches; those
are different cleanup scopes. The default `free-disk-space` workflow removes neither.
Deliberate download-cache cleanup leaves compiler payloads and manager selection
state intact; whole-store removal requires reinstalling the selected environments.
Do not replace `HOME`, change account defaults, edit shell profiles, clear Cargo
configuration/credentials, or bypass configured compiler caches to achieve
isolation.

Inspect the plan before investigating a suspected backend problem.
It works without mise. Use `kio-ci toolchain bootstrap` to obtain just
the verified manager. Verify tools and run each endpoint in its own
process. For example, with both Python environments installed, run

```sh
kio-ci toolchain plan python --for-tests
kio-ci toolchain verify python --for-tests
kio-ci exec --toolchain=python --environment=python3_10 -- python3 --version
kio-ci exec --toolchain=python --environment=development -- python3 --version
```

Use `kio-ci toolchain env --core --format=sh` to print the activation
commands for a shell. Check its exit status before evaluating the output.
For GitHub Actions, use `--format=github` through the shared setup action.
A missing tool or a tool from the wrong store is a provisioning error.
See [installation](../../INSTALL.md) for setup and helper selection.

Verified execution uses an offline configuration snapshot. The
[snapshot inputs](../../ci/src/toolchain/snapshot.rs) include all tracked
mise environments. Adding, changing or removing one overlay or lock can
invalidate the selection for every language. After such edits, verify
the whole selection needed by the planned checks. Use the
[setup procedure](../../INSTALL.md#select-target-language-toolchains)
for missing snapshots. Verify again with the same flags. A successful
development check alone does not cover the separate test environments.

Upstream version discovery and native lock regeneration run the pinned
bootstrap executable from an ordinary shell against the tracked checkout configuration;
see [upgrade-deps](../skills/upgrade-deps/SKILL.md) for that maintenance path.
Do not update pins or locks inside an activated snapshot.

Ordinary CI restores the actual owned stores, verifies them even on cache hits,
and saves only after successful complete setup.
[`kio-ci toolchain key`](../../ci/README.md#inspect-host-tools) derives the key
from platform, exact configuration, provisioning recipes, store root, and
selection. Include delegated child stores; general mise caching alone omits
them. Receipts record observations and never become another editable pin source.
Release preparation uses [`kio-ci toolchain test-install`](../../ci/README.md#test-an-installation)
with a fresh store and retains the receipt and logs. A successful
`toolchain smoke` run alone cannot establish that downloads work. See the release skill for outage handling and publication ordering.

## Compiler cache

When using the managed helper, activate it in the calling shell before
the first scheduled build. Starting a long-lived cache server inside
`kio-ci exec` can keep a compiler slot occupied after the command exits.

```sh
activation=$(kio-ci toolchain env rust --helpers=sccache --format=sh) || exit 1
eval "$activation" || exit 1
export SCCACHE_IDLE_TIMEOUT=0
sccache --dist-status >/dev/null || exit 1
```

Two cache layers accelerate the compiled backends, stacked: the **test-runner artifact cache** (content-addressed compiled binaries, keyed by source bytes + toolchain) sits above the **sccache compiler wrapper** (object-level rustc caching). A warm artifact cache skips the compile entirely; sccache only speeds up the artifact cache's *misses*, and only for rust.

### Test-runner artifact cache

The native test runners reuse content-addressed artifacts across warm runs. Rust caches a package rlib and a driver binary. Go, Haskell and Swift cache one final binary. Java caches the class files from a successful isolated JDK compilation and runs the JVM on every invocation. The cache machinery, its keying, the path-neutral artifacts, and the env-var grammar live in [`ci/infra/kio-test-runner-rs/README.md`](../../ci/infra/kio-test-runner-rs/README.md) § Runner build cache and compiler wrappers.

Sibling worktrees share `$XDG_CACHE_HOME/kio/` or `~/.cache/kio/`.
The launcher partitions artifacts by suite, backend, generation baseline,
environment and tool version. Use `kio-ci cache info` to inspect usage.
To isolate a run of one suite, pass `--cache-base=DIR` to `kio-ci test run`.
Use the same directory and `--suite=NAME` with `kio-ci cache` to inspect it.

Each partition has its own `KIO_TEST_RUNNER_BUILD_CACHE_SIZE` budget
(default `8G`). Eviction reclaims idle artifacts in least recently used
order. Clearing a shared partition affects every worktree. Follow
[Caches and generated output](../skills/free-disk-space/SKILL.md#caches-and-generated-output) and preview the selection
before removing anything.

`KIO_TEST_RUNNER_COMPILER_WRAPPER` ties the two layers together for rust: it wraps the artifact cache's *miss* compile as `<wrapper> rustc …`, so `KIO_TEST_RUNNER_COMPILER_WRAPPER=sccache` makes a cold rust artifact cheaper without changing the artifact key (the key uses the real rustc identity). The Go, Java, Haskell, and Swift runners ignore the wrapper — sccache wraps C/C++/rustc-shaped compilers and rejects `go` / `javac` / `ghc` / `swiftc` (it passes `-E`) — so for those backends the artifact cache or direct compiler invocation is the only acceleration layer.

The debug-only `KIO_DEBUG_TEST_RUNNER_COMPILER_OBSERVER` is not another cache or toolchain wrapper: it observes actual native compile invocations for all five compiled runners and remains active when the artifact cache is disabled. Its usage and exact scope live in [`local-performance.md`](local-performance.md#debug-probes).

This is the test-runner artifact cache only. The kio BUILD cache (`out/.kio-cache/`, cleared by `kio cache clear pkg`) is a separate, worktree-local cache — see [`local-ci.md`](local-ci.md) § Kio-semantic caches.

### sccache compiler wrapper

[sccache](https://github.com/mozilla/sccache) **v0.15.0** is provisioned by mise in the image (on `PATH` through mise shims); the image only makes the binary available, and enabling it for local Cargo remains opt-in. The launcher prepares readiness probes for configured wrappers.
The scheduler runs those probes without knowing the tool names.

To enable it for Cargo builds and Rust-backend golden/test-runner compiles, set the wrapper environment once in your shell profile / a sourced env file:

```sh
export RUSTC_WRAPPER=sccache
export KIO_TEST_RUNNER_COMPILER_WRAPPER=sccache
```

> **⚠ When sccache is configured as a compiler wrapper, before any build or `kio-ci test run` export `SCCACHE_IDLE_TIMEOUT=0` and contact or start the daemon with `sccache --dist-status >/dev/null`.** Check the Cargo wrapper environment variables below, `KIO_TEST_RUNNER_COMPILER_WRAPPER`, and effective Cargo configuration; a build with no sccache wrapper needs no daemon. With the repository's pinned sccache, `--dist-status` contacts an existing daemon or starts one; `--show-stats` reports statistics and can succeed without a live daemon. If the first `rustc` instead spawns the daemon lazily inside admitted compiler work, the long-lived daemon can inherit and pin that compiler lease and **deadlock later work**. The fingerprint is a near-idle machine with the build/agent stalled and **no `rustc`/`cargo` running**.
>
> `SCCACHE_IDLE_TIMEOUT=0` is load-bearing: the default ~600s idle shutdown lets the daemon exit during any non-build gap, so the *next* build re-opens the lazy-spawn window the pre-start was meant to close. With the timeout disabled the daemon stays up for the whole session.
>
> Once a daemon is running, **do not stop or restart it mid-build.** A restart while a build is in flight makes that build respawn the daemon inside admitted work, re-triggering the exact deadlock above. Recover at most once, with no build in flight: run `sccache --stop-server`, export `SCCACHE_IDLE_TIMEOUT=0`, then contact or start it with `sccache --dist-status >/dev/null`; let no build start until that probe succeeds. This is a recurring trap — recognize it on sight rather than re-diagnosing. Full detail in the § Knobs note below and [`local-performance.md`](local-performance.md) § Fanning out building agents.

`RUSTC_WRAPPER` covers Cargo; `KIO_TEST_RUNNER_COMPILER_WRAPPER` covers compatible direct compiler invocations from the Rust test runner.

`sccache` does not require `CARGO_INCREMENTAL=0`. That variable disables Cargo's local incremental artifacts and lets sccache cache more first-party crate compilations. Choose the tradeoff for the work pattern described in [`local-performance.md`](local-performance.md#one-worktree) and [Multiple worktrees](local-performance.md#multiple-worktrees).

Prefer environment variables over creating new local Cargo config files. They cover both direct shell commands and the launcher, and avoid per-worktree config drift:

```sh
export RUSTC_WRAPPER=sccache
export KIO_TEST_RUNNER_COMPILER_WRAPPER=sccache
# Optional: choose a shared cache location before the sccache server starts.
export SCCACHE_DIR="<shared-worktree-cache-dir>"
# Optional: use only for a sccache-first profile aimed at fresh worktrees.
export CARGO_INCREMENTAL=0
```

Set the chosen setup once, not as a per-command prefix, so every `cargo`, `kio-ci exec cargo`, and test-runner invocation inherits it. Knobs:

- `SCCACHE_DIR` relocates the cache; `SCCACHE_CACHE_SIZE` bounds it. Both are read by the sccache **server** when it starts — it runs as a per-machine daemon, so a value exported *after* the server is already running takes effect only after a restart. Restart the daemon only with **no build in flight** (§ sccache compiler wrapper warning) — never to pick up a knob mid-build. `sccache --show-stats` (read-only) reports available cache statistics; it is not a daemon-liveness probe.
- Default cache location is `~/.cache/sccache` (or `$XDG_CACHE_HOME/sccache`), ~10G.
- `SCCACHE_IDLE_TIMEOUT=0` keeps the daemon alive for the whole session. The default ~600s idle shutdown lets it exit during a non-build gap, re-opening the lazy-spawn deadlock window the explicit start was meant to close; set it whenever you pre-start the server.
- With sccache configured, export `SCCACHE_IDLE_TIMEOUT=0`, then contact or start the server with `sccache --dist-status >/dev/null` before `kio-ci test run`, rather than letting the first `rustc` spawn it lazily. Local CI entry points perform an early fail-fast check for wrappers configured explicitly through their environment and recheck at the last safe point after each newly acquired compiler admission. A nested compiler command carrying that same canonical inherited compiler lease reuses its already-established readiness; no result is persisted across independent leases. The session-level check remains required because the launcher cannot discover a wrapper hidden in Cargo configuration.

Inspect the effective local setup with:

```sh
printf 'RUSTC_WRAPPER=%s\n' "${RUSTC_WRAPPER-}"
printf 'RUSTC_WORKSPACE_WRAPPER=%s\n' "${RUSTC_WORKSPACE_WRAPPER-}"
printf 'CARGO_BUILD_RUSTC_WRAPPER=%s\n' "${CARGO_BUILD_RUSTC_WRAPPER-}"
printf 'CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER=%s\n' "${CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER-}"
printf 'CARGO_INCREMENTAL=%s\n' "${CARGO_INCREMENTAL-}"
printf 'KIO_TEST_RUNNER_COMPILER_WRAPPER=%s\n' "${KIO_TEST_RUNNER_COMPILER_WRAPPER-}"
printf 'KIO_CI_SERIALIZE_CARGO=%s\n' "${KIO_CI_SERIALIZE_CARGO-}"
command -v sccache >/dev/null && sccache --show-stats
```

For each Cargo invocation, inspect `.cargo/config.toml` and `.cargo/config` in
its actual working directory and every ancestor, plus `config.toml` and
`config` in `CARGO_HOME` (`~/.cargo` by default), and any explicit `--config`
override. These files may set `build.rustc-wrapper`,
`build.rustc-workspace-wrapper`, `build.incremental`, or `[env]` values even
when the shell variables above are empty. The printout alone cannot establish
that no wrapper is configured. Prefer changing the shell environment for a
session; edit or add Cargo config only as a deliberate local policy.

Rust runtime cases compile generated host code through the fixed Rust test runner outside Cargo's normal `rustc-wrapper` path. For those, set `KIO_TEST_RUNNER_COMPILER_WRAPPER=sccache` alongside the Cargo wrapper when running the test runner locally; it wraps compatible direct compiler invocations from that runner. Emission `run.sh` files instead invoke their host toolchain by bare command name through the harness's compiler-admission proxy; the test-runner wrapper does not apply to them. GitHub CI still relies on `Swatinem/rust-cache` for Cargo artifacts, and Linux test-runner jobs additionally set `KIO_TEST_RUNNER_COMPILER_WRAPPER=sccache` when the mise-provisioned binary is present.

## tree-sitter WebAssembly builds

The `highlight-agreement` and `vscode-e2e` orchestrators compile the `tools/tree-sitter-kio` grammar to WebAssembly with `tree-sitter build --wasm`. On first use `tree-sitter` downloads a wasi-sdk toolchain (LLVM plus the `wasm32-wasi` sysroot, a few hundred MB) into `~/.cache/tree-sitter/wasi-sdk` and reuses it thereafter. The image provisions the `tree-sitter` CLI but does not pre-populate that per-machine cache.

On a fresh machine or after the cache is cleared, a full parallel gate (`kio-ci test run`) starts both wasm-building orchestrators against the cold cache at once; they race to download the same sdk into one directory, and a build that observes the half-written sysroot fails with `'stdlib.h' file not found`. Warm the cache once, serially, before the first parallel gate:

```sh
( cd tools/tree-sitter-kio && tree-sitter build --wasm -o kio-prewarm.wasm && rm -f kio-prewarm.wasm )
```

The single build completes the download; the concurrent orchestrators then reuse the cache and the race is gone. Broad-gate scheduling does not reliably avoid it — the two wasm tasks can still be scheduled in the same window — so pre-warming is the dependable fix.

## Scheduler-native Cargo serialization

As an agent, prefer the shared scheduler for standalone tools when the launcher
supports the operation, especially when other builds or linked worktrees
are active. The [native entry point](ci-development.md#verify-standalone-commands)
supports `kio-ci exec cargo`, `kio-ci exec kio` and `kio-ci exec wasm-pack`.
Use an ordinary shell for a long-lived session such as `kio check --linger`.
A background worker can inherit a compiler slot until the session expires.
For a build that runs several tools, schedule the whole command once.
For example, use `kio-ci exec -- npm run build` in `website/` (`npm.cmd` on Windows).
For a tool such as Lean, use the documented proof command for a suite
and invoke the tool directly for a focused check. A direct invocation
is also fine for setup, troubleshooting or an isolated build. It does
not join the queue. The compiler cache and version requirements still apply.

This recommendation concerns the commands agents run. Keep standalone
project builds independent of CI. When testing one of those builds,
arrange scheduling in the CI caller and let the build invoke its own tools.

Run `kio-ci exec cargo` from the owning workspace or pass
`--manifest-path kio-rs/Cargo.toml` to the Cargo subcommand from
the repository root. The launcher preserves the working directory.
Keep Cargo's own subprocesses on the executable supplied by Cargo.
Emitted crates, fixture crates and public host builds use direct Cargo.

When `KIO_CI_SCHEDULE_DIR` is unset the launcher uses the
[shared queue](../../ci/README.md#scheduling-history) under
`scratchpad/ci/<machine>/scheduler/` in the primary checkout. The native scheduler owns all three resource
classes, and their only valid order is `work -> cargo -> compiler`. A
standalone invocation therefore takes `cargo -> compiler` when serialization
is enabled and only `compiler` otherwise. A caller already inside a scheduled
worker retains `work` first. No path acquires an earlier resource after a later
one.
One Cargo invocation consumes one compiler permit; the resource coordinates
Cargo with compiler-producing Kio commands and actual native compiler commands
but does not count or cap Cargo's individual `rustc` children.
Cargo retains ordinary admission; its nested compilers inherit that class.
The additional one-tree precaution for measured large native input closures
does not bound Cargo's internal fan-out or unmeasured native commands.
An automatic queue uses paced, best-effort CPU/memory feedback within
live CPU and fixed-capacity limits. See
[Shared work, Cargo, and compiler admission](local-ci.md#shared-work-cargo-and-compiler-admission)
for the policy and its limits.
Use `kio-ci test run --scheduler-compiler-jobs=N` to set a fixed shared
capacity at startup. Omit it to join without changing the limit. Use
`kio-ci scheduler status` to check the setting or `kio-ci scheduler set
--compiler-jobs=auto` to restore automatic scheduling.
Sibling worktrees have separate `target/` directories, while Cargo coordinates access
to the shared package cache under `CARGO_HOME`.

`KIO_CI_SCHEDULE=DISABLE` is the sole explicit scheduler bypass. It skips all
three resources (`work`, `cargo`, and `compiler`); it does not retain
serialization independently.
The internal `KIO_CI_SCHEDULE_HELD` and lease-descriptor inventory prevent
nested wrappers from reacquiring resources and are not user-facing bypasses.

Sibling worktrees share a Cargo permit. At up to 8 GiB total memory
`exec cargo` and `exec -- cargo` automatically coordinate with retained
compiler builds, including when using `--toolchain=rust`. A command
already holding a compiler permit cannot acquire an earlier resource.
Above that threshold or when capacity is unknown, direct launches use
ordinary compiler admission. To opt into serialization explicitly:

```sh
KIO_CI_SERIALIZE_CARGO=1 kio-ci watch-builds
KIO_CI_SERIALIZE_CARGO=1 kio-ci exec cargo test --manifest-path ci/Cargo.toml
```

This resource changes scheduling only; Cargo still runs and its fingerprints
remain the stale-artifact guard. A waiter consumes no compiler permit because
`cargo` is acquired first. `CARGO_BUILD_JOBS=1` instead serializes one Cargo
invocation's own codegen; it does not coordinate separate Cargo processes.

### Readiness hooks and process lifetime

Admission remains owned by the complete process tree on every supported host,
but completion is realized differently. Unix children inherit private lease
descriptors: the scheduled invocation waits only for the leader and returns its
status, while a surviving descendant keeps the resource occupied until its
last descriptor closes. A genuinely closed stdin stays closed. Windows children
are assigned to a kill-on-close Job Object before they begin running, and the
scheduler waits for that Job to drain after preserving the leader's status. A
closed stdin is mapped to `NUL`, giving the child EOF without an invalid native
handle. In both cases, a short-lived wrapper cannot free capacity while its
compiler remains active.

For resource-free whole-corpus supervision, a Unix child process group that
inherits the caller's controlling-terminal stdin receives foreground ownership
in its pre-exec hook and returns it after the complete group drains. This keeps
stdin a real terminal rather than replacing it with a byte relay. The transfer
is conditional on the supervisor still owning the terminal foreground and the
restore never overwrites a different live owner. Windows keeps the inherited
console handle while the native Job provides descendant ownership.

A long-lived compiler-cache daemon is the exception that must outlive the
admitted command without pinning it. The scheduler exposes one generic,
explicit post-admission readiness hook. On Unix the hook closes every validated
lease descriptor before `exec` and enters a distinct process group so its
descendants do not pin an enclosing corpus invocation's process group. On
Windows only the hook launches with Job breakaway semantics. Both paths wait
for the hook leader. The [native foreground command](ci-development.md#verify-standalone-commands)
prepares its probes in `ci/src/exec.rs`. The scheduler accepts explicit commands without recognizing
tools by basename. Each additional daemon-aware wrapper needs its own
adapter and documentation.

Platform-neutral policy, queue, crash-transition, and readiness tests run on
every host. The same native scheduler self-test runs on Linux, macOS, and
Windows. On Windows, `scheduler_job_nests_inside_an_outer_job` creates a real
outer Job before exercising the scheduler-owned inner Job. Target-only checks
prove compilation but cannot prove advisory-lock, descriptor inheritance,
suspended-spawn/Job assignment, breakaway, or complete descendant-drain
behavior.
