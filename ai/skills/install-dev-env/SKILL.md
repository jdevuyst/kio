---
name: install-dev-env
description: Provision a checkout's core Kio development environment and explicitly selected target-language toolchains, warm caches, and verify setup; mirrors INSTALL.md
allowed-tools: Read, Grep, Glob, Bash, Edit, Write
---

# Install the development environment

Automate [INSTALL.md](../../../INSTALL.md). Read it and
[local-tools.md](../../topics/local-tools.md) before provisioning; they own
the human setup procedure and tool/storage policy. Keep this workflow paired
with them. [audit-install](../audit-install/SKILL.md) checks the pairing.

## Select the setup scope

Inspect existing tools and the requested checks before installing. Linux/macOS
core setup includes Node.js, TypeScript, Python, Rust, Lean, Lake, Verus and
the general helper CLIs. Verify the core selection before a proof run. Windows core setup
provides the supported Rust/compiler development route. Select only the additional
languages the task needs. The Linux `kio-ci test run --profile=linux-ci` job needs all eight
languages even though each case executes one implementation. Do not choose an
installed subset to evade requested coverage.

On Apple silicon, check the [native prerequisites](../../../INSTALL.md#install-the-core-development-environment)
for the Intel builds of ShellCheck and `wasm-pack`. Verify both tools in
the selected environment before relying on the shell or website checks.

For a new checkout, build `kio-ci` with `sh ci/bootstrap.sh` or the
[PowerShell entry point](../../../INSTALL.md#build-the-ci-launcher-on-windows).
Press Enter to leave tools unchanged after building the launcher. For
automation redirect stdin and use the explicit commands below.
The plan reads checkout pins without installing any tools.

```sh
ci/target/debug/kio-ci toolchain plan --core
ci/target/debug/kio-ci toolchain plan swift,haskell
```

The image and editor hooks use `--minimal`. It omits Python and its type
checkers, Firefox and the proof tools.
Use `--core` for ordinary compiler development and full gates, including
inside a dev container. Both profiles reuse the same store.

`--supported-set` selects development languages for this OS.
`--portability-set` selects the smaller portability set on Linux.
macOS and Windows use the same set for both. An explicit request for
other languages warns that installation is best-effort. Check the
additional languages needed before choosing `--core --supported-set`.

## Provision

Trace the [storage impact](../../topics/cleanup.md#registration), including delegated downloads and installed versions. Update the [machine record](../../topics/scratchpad.md#ci-machines) within the authorized scope.

Follow INSTALL.md's native prerequisites, including the C/C++ compiler/linker
environment on Linux, Xcode's tools/SDK on macOS, and PowerShell 7 or Git Bash plus the
MSVC C++ build tools/Windows SDK on Windows. The installer bootstraps
the verified pinned mise itself; no account installation/profile edit is required.

```sh
ci/target/debug/kio-ci toolchain install --core
ci/target/debug/kio-ci toolchain install swift,haskell
```

The second command illustrates explicitly requested extras, not a standing
instruction to install them. For a full Linux environment use
`ci/target/debug/kio-ci toolchain install --supported-set --for-tests` after
core setup. `--for-tests` explicitly prepares the shared lower and upper
sampling pool; ordinary language/set installation remains development-only.
Use `kio-ci toolchain plan --supported-set --for-tests` to inspect it without installing target-language tools.
After pin changes, check the [configuration snapshots](../../topics/local-tools.md#toolchains-on-path-selected-execution-environments)
for every environment in the requested run, including unchanged languages.
Linux system libraries route through mise bootstrap and may need administrative
privileges.
On macOS, core setup's Python helper dependency is best-effort and warns before
setup; use `--portability-set` for the supported native target-tool subset alone.
On Intel Macs, both `--minimal` and `--core` include Rust and build
`cargo:ryl` from the same release used for the other platforms' binaries.
Allow time for this build. To select only that helper, use
`kio-ci toolchain install rust --helpers=cargo:ryl`.

Exact tool requests/download identities live in native mise config/lock files;
delegated manager/child pins live under `tools/toolchains/`. Project language
tools, managers and helpers share `.toolchains/`. Check `mise/helpers/` below
that root or the explicit `KIO_GENERAL_MISE_DATA_DIR` override.
The Java selection includes both the JDK and Maven.
For Swift's native archive/signature route and Linux GnuPG prerequisite, follow
[INSTALL.md's ownership exception](../../../INSTALL.md#tool-ownership-and-storage).
Use an explicitly selected absolute `KIO_TOOLCHAINS_ROOT` consistently when
sharing a store. Preserve account defaults, shell profiles, `HOME`, Cargo
configuration/credentials, and configured compiler caches.

For a named environment, pass the same `--environment=ID` to installation
and execution. Use `toolchain plan LANG --for-tests` to identify the
test environments for a host. Check the [baseline catalog](../../../ci/src/toolchain/catalog.rs)
before changing a generation or its endpoint mapping.

Optional report tools can require a local build. Install only what you need.
For example, use `ci/target/debug/kio-ci toolchain install rust --helpers=cargo:cargo-audit`
for Cargo audit. Activate that selection with
`kio-ci exec --toolchain=rust --helpers=cargo:cargo-audit -- cargo-audit audit`
from the crate directory using the full launcher path.

## Warm and verify

Use the [setup guide](../../../INSTALL.md#warm-caches) for optional
dev container cache warming. Follow the configured compiler-cache
readiness rule before building. Verify a focused command after setup.

```sh
ci/target/debug/kio-ci exec --toolchain=rust -- cargo --version
ci/target/debug/kio-ci exec --toolchain=rust -- cargo build --locked --manifest-path kio-rs/Cargo.toml
```

Choose coverage through [local CI](../../topics/local-ci.md).
After full Linux setup, follow [Build and check](../../../INSTALL.md#build-and-check)
for helper activation and `test preview --profile=linux-ci` before
running the hosted selection.

Execution verifies exact versions/origins and does not install missing tools.
Missing/wrong tools are setup failures; do not fall back to account compilers,
rewrite goldens, skip required checks, or change language contracts.

## Close gaps and report

Repair missing-tool provisioning only within the requested setup scope and
established ownership. Add general helpers to mise, direct target tools to
native mise config/locks, and delegated child requests to their existing handler
manifest. A changed procedure updates INSTALL.md and this skill together.
Do not install tools to conceal code failures or unavailable network services.

Route reproducible setup friction to INSTALL.md, agent mechanics to local-tools,
and container lifecycle changes to their scripts. Apply the
[no-leak portability filter](../../topics/no-leak.md) before documenting it;
machine-specific state belongs in the report. Report installed/reused tools,
selected environments and platforms, verification results, remaining prerequisites,
and failures outside provisioning scope.
