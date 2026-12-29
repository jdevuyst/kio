---
name: audit-install
description: Audit checkout setup coherence, exact toolchain ownership and activation, supported platform sets, INSTALL.md/install-dev-env pairing, and distributed install instructions
allowed-tools: Read, Grep, Glob, Bash
---

# Install and setup coherence audit

Read [INSTALL.md](../../../INSTALL.md),
[install-dev-env](../install-dev-env/SKILL.md),
[local-tools.md](../../topics/local-tools.md), and
[install-from-source.md](../../../docs/guides/install-from-source.md).
Check [the native installer](../../../ci/README.md#install-host-tools)
against the plan for the same checkout, store and environment. Exercise
the [concurrent installation and failure checks](../../topics/ci-development.md#inspect-the-tool-store)
and verify actual tool paths after installation. Compare named sets,
per-generation endpoints and the complete sampled version pool with the
runner's choices. Check the separate Node host and embedded engine.
Follow the macOS and Windows jobs through each bootstrap script and
`kio-ci toolchain install`. Check the same `--portability-set` reaches
environment export and a subsequent check finds each expected tool.
Trace image and lifecycle setup through the native launcher. Check the
[filtered build inputs](../../../.devcontainer/Dockerfile.dockerignore)
against the launcher's build and minimal profile dependencies. A full
checkout can hide missing inputs. Verify that the terminal hint distinguishes
the local compatible host tools from all supported backends.
This audit is read-only: do not install tools or mutate account configuration
unless the user separately requests setup or validation that requires it.

## 1. References and command contracts

Check every setup path/link and code-block command against the checkout.
Include base and optional mise configurations and locks, delegated manifests,
the bootstrap scripts, container lifecycle scripts and native jobs.
Check that the environment IDs have matching configuration and lock
files. For wrapped commands, check how the launcher resolves the program
on each listed platform, including Windows command scripts such as
`npm.cmd`. After bootstrap, exercise these read-only commands.

```sh
ci/target/debug/kio-ci toolchain --help
ci/target/debug/kio-ci toolchain list --format=ids
ci/target/debug/kio-ci toolchain list --supported-set --format=ids
ci/target/debug/kio-ci toolchain list --portability-set --format=ids
ci/target/debug/kio-ci toolchain plan --core
ci/target/debug/kio-ci toolchain plan --supported-set --for-tests
```

The [planner](../../../ci/README.md#inspect-host-tools) reads pins directly.
Check the [manager-only operation](../../topics/ci-development.md#inspect-the-tool-store)
on a cache hit and a miss, including corruption and concurrent setup.
Check the cached mise and Rustup binaries before the first version
probe, including during bootstrap. Check that the writer lock and
staging files are released. A plan must
not silently download or install target tools. Explicit
language requests, supported-set, portability-set, and exact-environment selection
must agree between help, implementation, INSTALL.md, and install-dev-env.

Test [uninstallation](../free-disk-space/SKILL.md#installed-tools) in disposable
stores. Keep two versions of a tool and pin the older one in an idle
checkout. Verify that `--obsolete` selects it with a warning, that
`--keep-worktree-pins` protects it and that an active reader blocks removal.
Exercise a noninteractive call, dry run, exact version, whole tool and
`--all`. Check the report accounts for retained space, aliases and
unmanaged data. Verify a retained tool offline after removal.
Run `kio-ci cache info downloads` and `kio-ci cache clear downloads`
in a disposable store with an isolated editor cache. Check the exact paths and sizes,
repeated clearing, tracked and private files, links and active users.
Ensure installed helpers still run offline and the GHCup catalog still
supports offline removal.

Check `sh ci/bootstrap.sh --help` before installing anything. In a
disposable store, compare a first build with a warm rerun. Check the
printed executable belongs to the invoking checkout and uses the pinned
Rust tools. A compilation failure must propagate without triggering a
reinstall. Check a linked checkout with the primary store and an
explicit override. Keep the manager-only operation separate. On Windows,
check both Git Bash and `pwsh -File ci/bootstrap.ps1` from INSTALL.md.
Exercise `test --help` on each executable. Both scripts must verify
the pinned installer and the installed manager before running them.
Try invalid checksums and paths containing spaces. Check that failure
releases the setup lock and leaves the caller's environment intact.

## 2. Version and mechanism ownership

Trace exact tool requests to native mise config/lock files or explicit delegated
manifests, not a duplicated workflow/script version table. Inspect root and
`.mise/config.<environment>.toml` overlays with their locks, `tools/toolchains/mise.version`
and checksums, `rustup.toml`, and `ghcup.toml`. Check both manager and child pins,
verified download identities, and required compiler options/components/targets.
A manager pin alone does not identify its compiler. Installation receipts are
observations, never editable pin authority.
Assess Swift's native archive/signature route against INSTALL.md's exception;
its required Linux signature check is not a checked-in archive digest.

For every platform and architecture advertised for a profile, check
the selected helper archives and their actual architectures. Flag
missing binaries and undeclared translation or source-build requirements.
Language-only installs can skip helpers used by the editor and CI.

Compare `toolchain plan --minimal` and `--core` on Intel Macs with their
Apple silicon and Linux counterparts. Verify that only Intel Macs build
`cargo:ryl` from the [same release pin](../../topics/local-tools.md#toolchain-provisioning-policy)
and that the installed version runs `repo-lint/github-lint`. Check the
helper stays pinned during `toolchain uninstall --obsolete --dry-run`.

Trace each general helper from installation through first use and normal
operation, including child processes and downloads. Check against the
[native and Node.js policy](../../topics/local-tools.md). Test with only
the declared tools available. Flag hidden interpreter requirements in
workflows, fixtures, embedded scripts and audit commands. Distinguish
host-specific checks such as Python typing from general tooling.

General helper CLIs remain mise-owned. Package-manager-backed mise entries
(`cargo:`, `npm:`, pipx) are legitimate; direct global package-manager installs
in setup callers are findings unless part of an explicitly owned manager route.
Optional Cargo-backed report tools remain in the optional configuration,
selected individually through `toolchain install rust --helpers=ID`, and absent from ordinary core setup.
Check inventory outputs against real mise entries; an inventory is not itself
an installer. Discover new manifest kinds rather than assuming only GHCup and
Rustup can delegate.

Check the exported environment with a different Rustup first on the
inherited PATH. A Rust selection must resolve the verified manager as
well as its compiler and Cargo, including when the distribution builder
runs without the proof tools.

Dependency discovery and lock maintenance use the pinned native mise executable
against tracked online checkout configuration, outside verified execution's
offline snapshot. Check that maintenance instructions update the real config/lock
owners rather than a copied snapshot and work without account mise activation.

Compare the [snapshot inputs](../../../ci/src/toolchain/snapshot.rs) with
the recovery instructions. Try changing one overlay in an isolated checkout.
Check whether a previously installed endpoint for another language still
verifies. Follow the documented recovery with the intended test selection,
then recheck both environments and the original checkout.

For installed package-manager-backed helpers, compare the selected executable
origin with its exact mise installation. Stale binaries in `CARGO_HOME/bin` or
another account directory must not shadow a pinned optional report/audit tool.

Compare setup profiles with the checks selected by default. Start from the
commands that actually use managed tools, including subprocesses, and trace
each one back to the planner. Look for tools needed by only one check that
are installed for everyone. Check the cost of their system dependencies
and whether contributors can add them as the development user.

Withhold a required tool in an isolated store. Preview must still list the
check. Excluding its consumers must leave unrelated checks runnable. Select
one consumer alongside an unrelated check. Decline the prompt, try Enter
and EOF, then repeat with redirected streams and in CI. Verify that no
check starts, that the command shown matches the install plan and that
only interactive runs prompt. Use a test installer in a disposable fixture
to exercise acceptance. Verify that the shared installation path runs,
checks the selection again and passes the verified tool to the worker.
Look for private installers in test drivers. Neither preview nor workers
may prompt or install managed tools. Verify that missing optional hosts
stay optional and that hosted jobs provision their selections.

Inspect `kio-ci toolchain install --core` and the bootstrap menu.
Compare the advertised choices to `toolchain plan` on each platform.
Exercise invalid input, Enter and EOF. With redirected streams or in CI,
no choice may be read. A captured bootstrap path must stay on one line.
Check that the combined choice adds only supported development languages
and that optional report tools require an explicit request.

Linux/macOS shared Node.js/TypeScript/Python/Rust target
installations and the verified Lean, Lake and Verus helpers serve core development. Helpers have their own directory under
the same root. Windows retains its Rust/compiler route. The human facade remains
thin; dependency closure, setup, verification, and execution have one shared
owner. Source builds and native SDK prerequisites are explicit.

## 3. Project storage, activation, and nonmutation

Follow [storage registration](../../topics/cleanup.md#registration) from the
installer and runner writes. Include delegated tools, optional environments
and redirected stores. Verify downloads reach the cache procedure and
installed versions reach their separate owner. Test an unlisted download
outside the checkout and an indexed cache with no cleanup route. Neither
should pass. In an isolated store, exercise a tool reusing a covered cache,
an interrupted install and a busy store shared by two checkouts. Verify
that active and offline inputs survive and the retained tools still verify
with networking disabled. Check the distinction between installation and reuse in
authorized machine records when available.

Trace mise data/cache/state/configuration roots and Rustup/Cargo/GHCup child
roots to `.toolchains/` or an explicitly selected absolute `KIO_TOOLCHAINS_ROOT`.
Compare the [native tool store](../../topics/ci-development.md#inspect-the-tool-store)
with the actual installation path in a linked worktree. Exercise a shared
override and check which checkout supplies the selected locks.
Verify helper origins in `mise/helpers/` under that root, even with an ambient
`MISE_DATA_DIR`. Repeat with a separate `KIO_GENERAL_MISE_DATA_DIR`. Check
that hosted cache paths and image permissions cover the selected directories.
Compare `--minimal` and `--core` across planning, installation, verification
and activation. On Linux and macOS check that only core adds Python and
its type checkers, Firefox and the proof tools. Windows uses Rust in both.
Check that each editor hook uses the image's `--minimal` profile, including on
reattach. Run the launcher integration test
`editor_refresh_uses_the_active_launcher_or_bootstraps_once` against the
actual lifecycle scripts after changing the selected profile. Start with an
empty tool store. Check that the language server works without extra
downloads or compiling test binaries. Verify the first test run separately.
Removing a tool from the image must leave its checks in the standard gate.
Exercise the missing-tool diagnostic before compilation, add the tool as
the editor user and repeat the check. Include host guides and their controls.
Check that the Python stub check asks for the pinned mypy helper as well. Verify that bootstrap still offers
`--core` and the full gate provisions it.

Check that the development image installs tools as the editor user,
keeps installer downloads out of the image and leaves that user owning
the toolchain store. Look for evidence that they can add a second pinned
version of an installed tool. A writable directory alone does not let that
user change permissions on hard links to files owned by the builder.
Check setup-writer coordination and
idle-store cleanup guidance. No `HOME` replacement, account-default selection,
shell-profile mutation, or discarded Cargo configuration/credentials/compiler
cache may manufacture isolation. Follow actual child-manager invocations;
putting a binary below `.toolchains/` alone proves none of these properties.

Inspect `kio-ci exec --toolchain=LANG`, shell exports, and GitHub exports. Setup cannot alter
its parent's environment. Each process receives its own selection, including
PATH, manager homes, exact environment, native SDK settings, and nested tool
lookups. Confirm callers preserve cwd and verify each helper through `--helpers=ID` or the core exports.
Check that a helper sees its selected language and a changed executable
path fails verification before the command runs. Two installed endpoints must not share a mutable selection file
that makes concurrent jobs change each other's tools.

Check the optional shell hook in two trusted checkouts and outside them.
Include a missing build, a stale release and paths containing spaces.
Verify that an untrusted checkout cannot supply either command, the
container terminal selects the lifecycle compiler and launcher, and
explicit paths still work without shell activation.

Execution verifies versions and origins before launching, rejects missing or
mismatched tools, and disables install-on-execution. General mise activation or
an account `~/.ghcup/bin` directory cannot substitute for owned child selection.
For Haskell, verify both the selected GHC and cabal-install CLI, including
their owned origins and versions; an ambient executable with the expected
spelling is insufficient evidence.
With existing installations, non-mutating verification can provide local evidence:

```sh
ci/target/debug/kio-ci toolchain verify rust
ci/target/debug/kio-ci exec --toolchain=rust -- rustc --version
```

Use existing focused provisioning self-tests/receipts for configuration preservation,
cross-directory and concurrent selection, native paths, installation reuse, and
namespace/options handling. Compare the [native exports](../../topics/ci-development.md#inspect-the-tool-store)
with direct execution. Verify a failed selection emits no assignments
and unrelated variables stay private. Separate source inspection from actual platform
execution; an audit does not silently commission a cold multi-platform install.

## 4. Platform sets and setup callers

Trace a container reconnect after a pull changes toolchain pins, without
assuming a prebuild or content update ran first. If activation fails,
verify the hook preserves the cause and exit status, stops before the build
and explains how to refresh the checkout. Check the documented recovery
and a subsequent ordinary attach.

Compare supported and portability definitions with local instructions, GitHub
jobs, and container setup. Linux admits all eight current languages; macOS
supports JS/TS/Rust/Swift, Windows Rust. Native requests outside those sets,
including implicit core dependencies such as Python on macOS, warn upfront that
setup is best-effort; set flags exclude that remainder.
The smaller portability option remains available on Linux.

Native setup and GitHub use the same compiler version authority and route.
Check path conversion for Git Bash, native paths for PowerShell and SDK
resolution for macOS Swift. Explicit native SDK/image prerequisites do not authorize arbitrary
ambient compiler fallback. System libraries route through mise bootstrap with
manager-qualified specs and visible privilege requirements.

Full Linux sampling setup installs every configured backend and explicitly
prepares its selected compatibility environments with `--for-tests`, not only
whichever tools happen to be on PATH. Ordinary language/set setup stays confined
to the development environment. A smaller native job does not imply the complete
POSIX integration suite is supported. Test coverage must not contract silently
because provisioning failed. Check that a failed setup step in a pasted
shell example stops any steps that depend on it. Compare preview and run using
the same seeds for all sampled inputs.

Trace ordinary CI restore/verify/save ordering: the cache key includes platform,
exact config/locks, provisioning recipes, selected environments/tools and store-root
compatibility. Compare [native keys](../../topics/ci-development.md#inspect-the-tool-store)
in two checkouts with matching and divergent inputs. Check for one line
on stdout and no writes, including when the store does not yet exist.
Include child stores and check that a helper directory override changes
the key only for selections with helpers. Verify cache hits and save after all requested
setup succeeds. Release preparation uses the same routes with fresh install/download
roots and tiny native witnesses; cached success is not cold-install evidence.
Inspect the release owner's outage handling without weakening existing gates.

## 5. Human and agent guidance agree

Compare INSTALL.md and install-dev-env procedures by outcome: bootstrap, core
setup, explicit language/set/environment choices, optional report tools,
activation, cache warming, and scoped verification. Commands name the same
operations. Detection and optional automation are allowed additions; a missing
or contradictory core step is a finding. Prefer [shared scheduling](../../topics/local-tools.md#scheduler-native-cargo-serialization)
in tracked workspaces. Direct invocation is valid. Public instructions for
installed users or emitted projects use ordinary Cargo. Compare cwd,
subcommand, and arguments across that boundary.

Baseline examples resolve through the shared baseline/endpoint mapping to exact
environment IDs, with pins retained by provisioning. Both endpoints install
side by side and execute with separate process selections. Plain language/set
setup does not implicitly install every retained baseline/endpoint.

## 6. Distributed source installs and offline manual

INSTALL.md and install-from-source.md cross-links, requirements, and source-build
commands agree about their distinct full-development and minimal-install scopes.
Distribution and public source-build routes expose only the `kio` binary;
internal compiler, oracle, generator, and runner binaries remain repository tools.

Every distributed route carries the complete offline manual. Inspect Git-free
packaged-crate builds and unrelated-directory installed-binary access. Require
actual native Windows tar.exe, macOS, and Linux extraction evidence, including
published pipe/named-file forms, byte parity, and cmd.exe/PowerShell >=7.4 transfer.
Check conventional alternatives without ignore-zeros as well as the default format.
Record versions/commands; upstream manuals or Linux bsdtar do not prove native
behavior. [audit-bundled-docs](../audit-bundled-docs/SKILL.md) owns detailed
inventory, freshness, and binary-size checks.

## Report

Report findings with file/line and concrete failed invariant, grouped by broken
references/commands, pin or mechanism ownership, storage/activation/nonmutation,
platform/cache integration, guidance drift, and distributed-install consistency.
State which conclusions came from source, existing receipts, or executed checks,
and identify missing platform evidence without treating it as a pass.

Default: report only. With a fix directive follow
[audit-fix-mode.md](../../topics/audit-fix-mode.md), re-sync paired owners, and
rerun affected checks.
