---
name: clear-unused-toolchains
description: Identify or retire unused installed compiler, runtime, SDK and helper versions after a Kio upgrade or during disk cleanup.
allowed-tools: Read, Grep, Glob, Bash, Skill
---

# Clear unused toolchains

Start with a read-only inventory. Apply the [resource checks](../free-disk-space/SKILL.md#before-removal)
on each host. Resolve [tool ownership](../../../INSTALL.md#tool-ownership-and-storage),
manager homes, redirected stores and [installation history](../../topics/scratchpad.md#ci-machines).
Identify exact versions, locations, manager, aliases, allocated space and
consumers. Send disposable downloads to [clear-caches](../clear-caches/SKILL.md#toolchain-downloads).

## Locate retained tools

Start at the [machine record](../../topics/scratchpad.md#ci-machines) in
the checkout that ran setup. A linked worktree can lack those ignored
notes. Use `git worktree list --porcelain` to locate the original checkout.
On the execution host compare the record with the actual stores, including
older roots no longer selected by the current shell.

- Compare the shared store printed by [native inspection](../../topics/ci-development.md#inspect-the-tool-store)
  across worktrees. Check each checkout's `.toolchains/`, explicit `KIO_TOOLCHAINS_ROOT`
  values and paths in setup and CI logs. Check `bootstrap/<version>/mise`
  (`mise.exe` on Windows) against each checkout's `tools/toolchains/mise.version`.
  Inspect the bootstrap executable, `mise/data/` for languages, `mise/helpers/`
  for helpers and the ordinary user mise store separately.
  Compare `kio-ci toolchain plan --core` and any selected `--helpers` with
  the installed versions. Include the store named by `KIO_GENERAL_MISE_DATA_DIR`
  when it differs from the project default. Run
  `mise ls --installed` with the matching executable and store settings.
  Resolve shims and aliases. A bare invocation can miss isolated installs.
- Follow delegated installations to the configured Rustup and GHCup roots.
  Check `http-kio-lean` and `http-kio-verus` in the helper store. Earlier
  checkouts may still use `verification/` in the project toolchain store.
  Include the manager executables, GHC and Cabal, proof tools, the Rust
  version used by Verus, browser downloads used as installed tools and
  optional audit helpers. Check direct installs against their actual paths
  and version output even if no package manager lists them.
- Include the executables installed by `wasm-pack`. Check `WASM_PACK_CACHE`
  and the platform's user cache for `.wasm-pack/`. Verify the paths used
  by the build. Inspect `wasm-bindgen-*/wasm-bindgen`, its test runner and
  `wasm-opt-*/bin/wasm-opt` with `--version`, including executable suffixes
  where applicable. Keep each tool's libraries with its executable. Check
  for builds in other projects using the same store and for active locks.
- Inspect the host package manager's installation records and relevant
  executables on the search path. Include supporting utilities and link
  [container and VM software](../clear-container-resources/SKILL.md)
  to the owning host. Repeat on each relevant remote host.

For each retained installation, give the next operator a way to locate the
exact version from a fresh shell. Test it without relying on an active
environment. Fix missing discovery steps and update the authorized machine
record for custom paths. Report any remaining gaps.

## Evaluate removal

Check [cleanup notes](../../topics/scratchpad.md#cleanup-notes) for
temporary installations outside the default stores and pending tests.

Compare installed versions with pins, locks and active selections across all
checkouts sharing that store. Include development and optional environments,
both pinned endpoints of each supported generation baseline, delegated
Rustup and GHCup installations, proof dependencies such as the Rust toolchain
used by Verus, running jobs, retries, rollback and offline use. A missing
reference in one checkout is insufficient. Report account-wide installations
and unknown ownership or consumers without changing them.

Preview each candidate with its evidence and reinstallation cost. Upgrading
a pin alone grants no uninstall authority. For an authorized, unused version,
recheck the exact manager, store, version and users. Use the owning manager's
supported version-specific removal and avoid changing defaults. Skip the
candidate if isolation or offline verification is uncertain. Verify remaining
environments offline with the checkout's selectors, measure actual recovery
and update the machine record within its writing permissions.
