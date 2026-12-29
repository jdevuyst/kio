# Installing Kio from a checkout

This guide sets up the pinned development environment used by Kio's
local checks and CI. For a minimal source build of only the `kio`
binary and VS Code extension, see
[`docs/guides/install-from-source.md`](docs/guides/install-from-source.md).

## Choose a setup path

For a ready-to-edit environment, use the dev container at
[`.devcontainer/`](.devcontainer/):

- VS Code: open the checkout and choose "Reopen in Container".
- GitHub Codespaces: open a Codespace from the repository.
- GitHub Pages: builds the website in the published dev container image.

Linux CI runs directly on hosted Ubuntu, using the same provisioning entry
points as local development.

For a local setup, install the [native prerequisites](#native-prerequisites)
and run one command from the checkout root. On Linux or macOS, run

```sh
sh ci/bootstrap.sh
```

On Windows, use [PowerShell or Git Bash](#build-the-ci-launcher-on-windows).
Both scripts build `kio-ci` with the pinned Rust compiler. In a terminal,
choose the core tools or add all supported backends for your OS. Press
Enter to finish with just the launcher. You can return to the menu with
`./ci/target/debug/kio-ci toolchain setup`.

In CI or with redirected input or output, the scripts print the launcher
path on stdout and the next commands on stderr. Use an explicit
[installation command](#install-the-core-development-environment)
to install additional tools.

### Build the CI launcher on Windows

Install the [native prerequisites](#native-prerequisites). From the
checkout root, run the following in PowerShell 7.

```powershell
.\ci\bootstrap.ps1
.\ci\target\debug\kio-ci.exe test --help
```

Alternatively, use Git Bash.

```sh
launcher=$(sh ci/bootstrap.sh) && "$launcher" test --help
```

Both scripts use the same Rust version from [the tool configuration](.mise/config.toml)
and check Rustup against the [platform checksum](tools/toolchains/rustup.toml)
before running it. They share the checkout's tool store. Neither requires
a prior installation of Rust or mise.

## Checkout commands in your terminal

The dev container exposes `kio` and `kio-ci` in interactive terminals
automatically. On your own machine, you can use the explicit paths in
this guide or let [mise](https://mise.jdx.dev/cli/activate.html) select
the tools as you move between trusted checkouts.

For the optional hook, use a personal installation of mise on `PATH`.
The copy managed by `kio-ci` belongs to its tool store. Add the line
for your interactive shell to its startup file.

```sh
# Bash (~/.bashrc)
eval "$(mise activate bash)"

# Zsh (~/.zshrc)
eval "$(mise activate zsh)"
```

A Bash login shell should source `~/.bashrc` from its login profile.
Open a new terminal, including when working inside VS Code. Review
`.mise/config.toml` and run `mise trust .mise/config.toml` from the
checkout root if you trust it. Repeat this for each checkout you use.

The hook puts [two launchers](tools/commands/) on `PATH`. They run the
debug builds in this checkout and explain how to build a missing command.
For example, run `kio-ci test --help` after bootstrap. With the Rust tools
installed, build the checkout compiler from the repository root.

```sh
kio-ci exec --toolchain=rust -- cargo build --locked --manifest-path kio-rs/Cargo.toml --bin kio &&
  kio --version
```

Use an explicit path for a release build or a custom Cargo target directory.
For a single command with managed tools, use `kio-ci exec`. Evaluating
`kio-ci toolchain env` in the shell selects a fixed environment and disables
mise’s project hooks there.

## Tool ownership and storage

`.mise/config.toml`, `.mise/config.optional.toml`, `.mise/mise.lock`, and
`.mise/mise.optional.lock` own exact tool requests and resolved downloads.
Additional exact environments use `.mise/config.<environment>.toml` and their
matching lock files. `development` selects the base configuration.
These exact environments are distinct from a generated-code baseline.

Swift uses native mise archive selection, not a checked-in per-archive digest.
Linux setup supplies system GnuPG and requires upstream signature verification
with a project-owned keyring; macOS uses the native package route.

Linked worktrees share the main worktree's gitignored `.toolchains/`
directory by default. Core development and backend checks share
Node.js, TypeScript, Python and Rust. Mise keeps pinned helpers in
`.toolchains/mise/helpers/` and language tools in `.toolchains/mise/data/`.
An activated mise session does not redirect these installs. To reuse a separate
helper store, set `KIO_GENERAL_MISE_DATA_DIR` to its absolute path for both
installation and use.

Mise installs direct tools where suitable. Delegated managers have explicit
owners under `tools/toolchains/`: `mise.version` and `mise.sha256` pin the
bootstrap, `rustup.toml` pins Rustup and its bootstrap checksums, and
`ghcup.toml` pins child GHC and cabal-install versions and verified upstream metadata. GHCup
itself is pinned in mise. A manager version alone does not pin its compiler.
The [native installer](ci/README.md#install-host-tools) selects, installs
and verifies these tools. Use `kio-ci exec` to run a command with them.

Tools installed by a mise-managed package-manager backend count as
mise-owned: `cargo:*` entries use Cargo, `npm:*` entries use npm, and
pipx-backed entries use pipx, but the tool name and version still live
in the mise config and lock files. Do not add direct `cargo install`,
`npm install -g`, or `pipx install` setup steps.

The pinned inventory includes:

- language and backend tooling: Node.js, Rust, Python, Go, Java, Swift,
  and `ghcup` for GHC;
- repo and workflow tools: `tree-sitter`, `actionlint`, `zizmor`,
  `sccache`, `shellcheck`, `ripgrep`, `ryl`,
  pipx-backed `mypy`, npm-backed TypeScript, `pyright`, and `markdownlint-cli2`;
- optional report/audit CLIs: `cargo-fuzz`, `cargo-mutants`,
  `cargo-llvm-cov`, and `cargo-audit` through mise's `cargo:`
  backend;
- `wasm-pack` and `dist` (release binaries and installers) through
  mise's `aqua:` backend;
- Firefox for website smoke checks and rendered captures through mise's
  `http:` backend, with the same pinned Playwright browser revision on every OS.

The Cargo-backed report/audit tools may still compile from source, so
the dev container and baseline local setup do not install them.
They stay pinned in mise and are installed only when a deep report,
audit, or dependency-upgrade pass needs them.

Owned Rustup and GHCup child stores also sit below `.toolchains/`. Setup
does not change account-wide compiler defaults or shell profiles. Cargo
configuration, credentials, and configured compiler caches remain available
to repository builds. OS libraries and native SDKs remain external prerequisites;
the project directory does not contain a complete operating system.

Set `KIO_TOOLCHAINS_ROOT` to an absolute directory before setup and execution
to share an explicitly chosen store across worktrees. Keep that value consistent
for its users. Installations can coexist, and each command selects its own exact
environment. Remove or replace a store only while none of its tools are running.
Deleting `.toolchains/` removes project tool installations and download caches;
the tracked pins remain available for reinstalling. A helper directory outside
the project store stays intact.

## Native prerequisites

Run `ci/bootstrap.sh` from a POSIX shell on Linux or macOS. On Windows,
choose PowerShell 7 or Git Bash. The shell bootstrap uses `curl` and either `sha256sum`
or `shasum`. On Windows it also uses `cygpath` to translate file paths.
The PowerShell bootstrap uses native paths and PowerShell's download
and checksum commands.

Rust builds also need the platform's native compiler/linker environment. On
Debian/Ubuntu, provide the C/C++ compiler, linker, and development headers
supplied by `build-essential`. On macOS, install Xcode's command-line tools
and SDK. Windows uses Rust's MSVC toolchain and needs Visual Studio Build Tools
with the C++ build tools and Windows SDK; Git Bash alone does not supply them.
These native prerequisites are separate from managed compiler downloads.

The installer obtains the exact checksum-verified mise bootstrap below
`.toolchains/`; no account mise installation, shell activation, or profile edit
is required. Existing mise sessions can continue to manage general tools.

## Install the core development environment

After building the launcher, you can inspect the plan before installing.

```sh
./ci/target/debug/kio-ci toolchain plan --core
./ci/target/debug/kio-ci toolchain install --core
```

The core command installs Node.js, TypeScript, Python, and Rust into the
project store along with the development helpers. On Linux and macOS
(x86-64 and ARM64) these include [Lean, Lake and Verus](verification/README.md).
Allow several GiB for the proof tools.
It does not install every target language or optional report tool. On Windows,
the same command selects the supported Rust/compiler development environment
without the unsupported general helper pool.

The Linux dev container and its editor hooks use
`ci/target/debug/kio-ci toolchain install --minimal`. This gives you
Node.js, TypeScript, Rust and the tools to build Kio, edit code and run
focused checks. For example, try `ci/target/debug/kio-ci test run repo-lint`.

On Apple silicon, both `--minimal` and `--core` need Rosetta to run
the pinned Intel builds of ShellCheck and `wasm-pack`.

On Intel Macs, allow extra time for the first `--minimal` or `--core`
installation. The pinned release of the YAML linter `ryl` has no Intel Mac
binary, so mise builds that release with the project's Rust toolchain.
The plan lists `cargo:ryl` on Intel Macs and `github:owenlamont/ryl` on
Apple silicon and Linux.

Run the core install above before a standard test run. It adds Python and
its type checkers, Firefox and the proof tools. Both profiles use the same
store. To add just the browser for `website-e2e`, run
`ci/target/debug/kio-ci toolchain install js --helpers=http:kio-firefox`.

If a required managed tool is missing, `kio-ci test run` prints the install
command. In an interactive terminal, answer `y` to install the tools and
continue. Enter or `no` stops the run. In CI or with redirected input or
output, the command fails without waiting for a response. Automatic backend
discovery still skips unavailable optional tools.

On macOS, core setup includes Python for helper dependencies and warns that this
additional setup is best-effort. For the supported native portability tools alone,
use `./ci/target/debug/kio-ci toolchain install --portability-set`.
Use `--core --supported-set` together for the core tools and all supported
development languages. This is the second menu choice where it adds tools.

Development setup supports all eight target languages on the supported Linux
environment. The macOS supported set is JavaScript, TypeScript, Rust, and Swift;
the Windows supported set is Rust. These match the native GitHub portability
jobs. Explicit requests for other macOS/Windows languages print a best-effort
warning before setup and may need separately installed native prerequisites.
The full POSIX integration suite is not implied by the smaller native jobs.

Website browser tasks use Firefox on Linux x64/arm64 with an Ubuntu 22.04-compatible
GTK3 runtime, macOS 14+ x64/arm64, and Windows 11+ x64. The runtime-package helper
installs Linux libraries for Ubuntu 22.04/24.04/26.04 and Debian 12/13 through
mise bootstrap; it does nothing on macOS or Windows. The browser is installed,
versioned and removed by mise, not by an OS browser installer. It uses Playwright's
Firefox automation defaults with the normal OS content sandbox. Those defaults
turn off cross-process iframes; these localhost checks do not certify retail
Firefox's isolation policy. A sandbox or library failure is a setup error, not
an instruction to disable the sandbox or skip the browser check.

Install optional report/audit harness tools only when you need them:

```sh
ci/target/debug/kio-ci toolchain install rust --helpers=cargo:cargo-fuzz,cargo:cargo-mutants,cargo:cargo-llvm-cov,cargo:cargo-audit
```

This prepares the pinned development Rust toolchain and installs
`cargo-fuzz`, `cargo-mutants`, `cargo-llvm-cov`, and `cargo-audit` via mise's
`cargo:` backend. Selecting `cargo-llvm-cov` also installs the matching
Rust `llvm-tools` component. These optional tools can take time to build.
To list the reports and inspect one without starting it, run these commands
at the repository root.

```sh
ci/target/debug/kio-ci report list
ci/target/debug/kio-ci report run fuzz --help
```

Each report activates the helpers it needs. For a standalone audit, use
`kio-ci exec --toolchain=rust --helpers=cargo:cargo-audit -- cargo-audit audit`
from the crate directory with the launcher's full path. Calling the plugin
directly avoids selecting a different copy under `CARGO_HOME/bin`.

If mise reports GitHub API rate-limit errors while resolving release
metadata, authenticate with the GitHub CLI (`gh auth login`) or set
`MISE_GITHUB_TOKEN` to a token that can read public release metadata.

## Select target-language toolchains

List all language IDs, then inspect the tools available on this machine.
The third command reads the checkout's pins and prints an installation
plan without installing anything.

```sh
ci/target/debug/kio-ci toolchain list --format=ids
ci/target/debug/kio-ci toolchain list
ci/target/debug/kio-ci toolchain plan swift,haskell
```

Choose one of the following commands. The first requests two languages.
The others use the supported set for this OS or the portability set.

```sh
ci/target/debug/kio-ci toolchain install swift,haskell
ci/target/debug/kio-ci toolchain install --supported-set
ci/target/debug/kio-ci toolchain install --portability-set
```

The Linux portability set is JavaScript, TypeScript, and Rust; macOS adds
Swift; Windows selects Rust. The portability set is also available on Linux.
Set selection installs the ordinary development environment, not every retained
exact version. Selecting a smaller set does not satisfy a check that requires
all eight languages.

To sample pinned versions, prepare the compatibility endpoints with
`--for-tests`. Local discovery can use tools you already have.

```sh
ci/target/debug/kio-ci toolchain plan --supported-set --for-tests
ci/target/debug/kio-ci toolchain install --supported-set --for-tests
```

The modifier also works with `--portability-set` or explicit languages. It
prepares the requested test pool; ordinary language/set installation retains
its development-only scope.

If a pinned run reports a missing configuration snapshot after you change
checkouts, rerun `toolchain install` with the languages and options you need.
Include `--for-tests` for the pinned test pool. Each environment records the
checkout’s mise configuration, so a change to one language can require
refreshing another even when its compiler is already installed.

To see which versions are installed and how much space they use, run
`ci/target/debug/kio-ci toolchain list --installed`. See
[Removing installed tools](ci/README.md#removing-installed-tools) to
preview obsolete versions and check which worktrees may need them again.

Selecting Java installs and verifies both the JDK and Maven, including when
Java is selected through a supported set or test environment.

Setup reuses verified installations and checks the selected executable origins
and versions. Missing or mismatched tools fail; ambient account tools are not
a substitute. On Linux, the shared owner installs needed distro libraries with
`mise bootstrap packages apply` and manager-qualified package specs such as
`apt:libgmp-dev`. This can require administrative privileges. On macOS, Swift
requires Xcode's command-line tools and SDK. Windows needs the native build tools for each selected language.

## Execute in an exact environment

`kio-ci exec` checks the tools before launching the command and leaves the
parent shell unchanged. It keeps the current working directory and never
installs missing tools. For example, after installing Python, run

```sh
ci/target/debug/kio-ci toolchain verify python
ci/target/debug/kio-ci exec --toolchain=python -- python3 --version
```

On Windows the Python executable is `python`. To prepare a different
version, use the same environment ID for planning, installation and
execution. The [baseline catalog](ci/src/toolchain/catalog.rs) lists the
environments for each language.

```sh
ci/target/debug/kio-ci toolchain plan python --environment=python3_10
ci/target/debug/kio-ci toolchain install python --environment=python3_10
ci/target/debug/kio-ci exec --toolchain=python --environment=python3_10 -- python3 --version
```

Separate processes can select different installed environments concurrently.
For several commands in a shell, see [environment exports](ci/README.md#inspect-host-tools).

## Generation baselines and test endpoints

A generation baseline selects the generated code's compatibility contract;
an exact environment selects installed tools. To prepare Python's `v3_10`
baseline test endpoints:

```sh
ci/target/debug/kio-ci toolchain install python --baseline=v3_10
ci/target/debug/kio-ci toolchain install python --baseline=v3_10 --endpoint=lower
ci/target/debug/kio-ci toolchain install python --baseline=v3_10 --endpoint=both
```

A baseline request defaults to `upper`. That installs the version pinned for
the baseline's ceiling, or the implementation's latest pin for an open-ended
baseline. `lower` installs the pinned release on the floor line. Testing that
patch establishes evidence for that patch alone. `both` prepares each distinct
pin side by side. Select one environment per process.

```sh
ci/target/debug/kio-ci exec --toolchain=python --environment=python3_10 -- python3 --version
ci/target/debug/kio-ci exec --toolchain=python --environment=development -- python3 --version
```

The [baseline catalog](ci/src/toolchain/catalog.rs) names one latest
environment per implementation.
Native mise locks and delegated manifests own the exact versions.
Ordinary language/set setup installs the development environment without every
retained endpoint. A baseline request applies to one explicit language.

Tool selection and execution evidence are separate: the ordinary JavaScript
and TypeScript runners embed QuickJS, so installing another Node.js version
does not change their runtime. Native Node host-interface witnesses test that
runtime; a TypeScript checker pass supplies a different kind of evidence.

## Python for the Python backend runner

The Python backend's test runner imports emitted packages with the local
Python interpreter: `python3` on Linux/macOS, `python` on Windows.
`.mise/config.toml` pins Python. Core development and Python-backend execution reuse
that project-owned installation through `kio-ci exec --toolchain=python`.

GHCup is an explicit delegated route: GHC and cabal-install versions are pinned
in `tools/toolchains/ghcup.toml`, and `kio-ci exec --toolchain=haskell -- COMMAND` supplies
the selected compiler and Cabal CLI. No `~/.ghcup/bin` profile edit is needed.

## Warm caches

The dev container fetches Cargo and npm dependencies and builds `kio-ci`
and the `kio` binary used by the editor. Cargo builds Rust test binaries
when you first run their tests. To repeat setup inside the container, run
`sh .devcontainer/on-create.sh` and `sh .devcontainer/update-content.sh`.

## Build and check

With the core tools installed, build Kio and run a JavaScript example
in a POSIX shell.

```sh
ci=./ci/target/debug/kio-ci
settings=$("$ci" toolchain env --core --format=sh) &&
  eval "$settings" &&
  "$ci" exec --toolchain=rust -- cargo build --locked --manifest-path kio-rs/Cargo.toml &&
  "$ci" test run goldens/00_success/exec_hello_world --impls=js
```

For broader coverage, run `"$ci" test preview` and `"$ci" test run`.
The runner reports the backends it discovers. To require a particular
pool, pass `--impls=js,rust`. Other checks can require additional tools.
See [tool versions](TESTING.md#tool-versions) and the
[runner guide](ci/README.md#select-repository-checks).

On Linux, install the development tools and test versions to run the
Linux CI job locally. The preview and the run each draw a sample of
cases, backends and versions. To repeat a particular selection with the
same tools and revision, pass the reported `--case-seed`, `--impl-seed`
and `--gen-seed` values to both commands.

```sh
ci=./ci/target/debug/kio-ci
"$ci" toolchain install --core --supported-set &&
  "$ci" toolchain install --supported-set --for-tests &&
  settings=$("$ci" toolchain env --core --supported-set --format=sh) &&
  eval "$settings" &&
  "$ci" test preview --profile=linux-ci &&
  "$ci" test run --profile=linux-ci
```

For repeated Rust-heavy builds you can optionally wire in the
[sccache](https://github.com/mozilla/sccache) compiler cache — mise
provisions the binary, but nothing turns it on by default. Casual
contributors can skip it. To enable it, export the wrapper and pre-start
the daemon once per shell session:

```sh
export RUSTC_WRAPPER=sccache
export SCCACHE_IDLE_TIMEOUT=0
sccache --dist-status >/dev/null
```

The pre-start matters once the wrapper is set: if the first `rustc`
spawns the daemon lazily inside scheduler-admitted compiler work, the
daemon can pin that lease and deadlock later admission.
`SCCACHE_IDLE_TIMEOUT=0` keeps the daemon alive so a later idle shutdown
doesn't reopen that window. Repository entry points use an isolated generic
readiness hook for explicitly configured wrappers, but a wrapper hidden in
Cargo configuration still requires this session-level pre-start.

## Caches

The main Kio-owned caches that build up as you work are:

- **Kio semantic build caches** live in `out/.kio-cache/` under each
  package workdir and keep warm `kio check` / `build` / `test` / `doc`
  fast. `kio cache path pkg` prints the location, `kio cache clear pkg` empties
  it, `kio cache gc pkg` sweeps stale entries, and `--no-cache` bypasses the
  cache for one run. The contract is [`specs/cli.md`](specs/cli.md) §
  `kio cache <subcommand>`.
- The **test-runner artifact cache** holds compiled per-golden binaries and Java class files,
  reused across runs and sibling worktrees at
  `$XDG_CACHE_HOME/kio/<suite>/` (else `~/.cache/kio/<suite>/`). It is
  the largest Kio-owned thing on a dev machine's disk, and self-bounds
  through a per-impl-target LRU cap, so it rarely needs manual clearing.
  Use [`kio-ci cache info`](ci/README.md#inspect-shared-runner-caches)
  to see the paths and sizes.
- The launcher and its build dependencies live in `ci/target/`. If you
  remove that directory, run the bootstrap script again.

## Troubleshooting

- A direct account mise command says the config is untrusted: trust this
  checkout before using that account session. Project setup and execution use
  their verified controlled configuration.
- A target-language executable is missing or has the wrong version: rerun the
  selected installer and `kio-ci toolchain verify`, then launch through
  `kio-ci exec --toolchain=LANG -- COMMAND`. Do not fall back to an OS compiler or interpreter.
- `ghc` is missing: install `haskell` and execute through
  `kio-ci exec --toolchain=haskell -- ghc --version`. A general mise shim does not select child GHC.
- Swift or Haskell backend runs fail on missing shared libraries: run
  `kio-ci toolchain install` with the language you are testing. That routes Linux system packages through mise bootstrap.
- A Cargo-backed mise tool takes a while to install: that is expected
  when mise's `cargo:` backend compiles the CLI from source.
