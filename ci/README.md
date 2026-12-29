# Running Kio checks

[Build the launcher](#run-a-standalone-tool) and run these commands from
the repository root. Preview lists the checks without starting them.

```sh
ci/target/debug/kio-ci test preview
ci/target/debug/kio-ci test run --keep-logs
```

The default run discovers local tools and draws one applicable backend
per case. Check the reported list. Use `--all-impls` to exercise every
applicable backend in the pool. Select `--all-cases` separately to run
every case. See `kio-ci test run --help` for the selection options.

For a single golden, use the [focused commands](../TESTING.md#local-iteration).
To reproduce a failure from [GitHub Actions](../.github/workflows/ci.yml),
start with the failing job's revision and command. Match the tools and
backend list, then reuse the reported seeds for cases, implementations
and generated programs. Check which work ran before comparing results.
The retained logs give the output of each check.

See the [CI design](DESIGN.md) for the principles behind these checks
and the [testing guide](../TESTING.md) for the coverage each change needs.

Use `kio-ci scratchpad path` from any worktree to find the shared
`scratchpad/` in the primary checkout. The command prints its absolute
path even if the directory does not exist. It creates nothing. Reports
and temporary test output stay in the checkout where you ran the command.

## Select repository checks

After [building the launcher](#run-a-standalone-tool), list the native
checks, preview a selection and run it with the same options.

```sh
ci/target/debug/kio-ci test list repo-lint
ci/target/debug/kio-ci test preview repo-lint --exclude=repo-lint/version-check
ci/target/debug/kio-ci test run repo-lint --exclude=repo-lint/version-check
```

Omit `--exclude` to run the whole native group. To run just one check,
replace the group with its full name, such as `repo-lint/skill-frontmatter`.
Exclusions apply to whole checks or groups. Each appears in the report.

For `repo-lint/markdown-lint` put `markdownlint-cli2` on the path.
`repo-lint/sh-lint` uses ShellCheck for scripts under `.devcontainer/`,
`ci/` and `test-data/`. `repo-lint/github-lint` needs actionlint, zizmor,
ryl, ShellCheck and Node.js. It checks the workflows and runs the
release automation self-tests without publishing anything.

`repo-lint/emissions-corpus` checks the layout of every backend bucket,
including targets outside a sample. It requires a public host client
in each bucket and verifies the build instructions in the case scripts.
It does not run those scripts.

Use `repo-lint/mutation-shard-selftest` to check the offline mutation
validator. It exercises missing and repeated results, edits to the
recorded outcomes and incomplete triage with two small synthetic shards.
It needs Git. It does not run mutations on the compiler.

Use `repo-lint/backend-api-stability` with a full Git checkout. It checks
the stability field in each host guide and backend spec and verifies
the transition trailers throughout the history, including merged branches.

Use `repo-lint/handbook-inventory` to compare the diagnostic handbook
with the compiler's keyword and exit-code registries. The test compiles
just the registries and the handbook checks with Rust.

Use `repo-lint/blog-lint` to check post filenames, titles, bylines,
quotation marks and revision pins on links to repository content.
The check includes new posts before they enter the Git index.

Use `repo-lint/dep-materialization` to check that dependency trees in
`test-data/` are committed and visible to Git. This reads a snapshot of
`HEAD`. The per-case checks regenerate the trees and compare their content.

Two checks cover dynamic loading. `repo-lint/dyn-load-prime-coverage`
uses the runner's protocol registry to check which success cases need
an interpreter run. `repo-lint/dyn-load-host-surface` checks the
scripted host packages marked `DYN_LOAD_HOST` and detects missing
markers. See [how the launcher reads the corpus](../test-data/README.md#how-kio-ci-finds-and-runs-cases).
Neither check runs the interpreter.

## Check a Rust workspace

List the available workspaces and choose one to format-check, lint and test.

```sh
ci/target/debug/kio-ci test list hygiene
ci/target/debug/kio-ci test run hygiene/kio-gen-rs
ci/target/debug/kio-ci test run hygiene/kio-ci hygiene/kio-ci-scheduler-rs
```

The last command checks the launcher and the scheduler separately, both
with locked dependencies. `hygiene/kio-test-runner-rs` lints and tests
each runner feature on its own. Select `hygiene/kio-test-runner-rs/common`
to lint every runner and run the tests that need no Python interpreter.
The `hygiene/kio-test-runner-rs/python` check runs the Python backend tests
with a verified interpreter. Both checks run by default.
`hygiene/kio-repl-wasm` also builds the
WebAssembly target and runs the library tests with wasm-pack and Node.
`hygiene/verification` checks formatting, lints and tests for the Rust
verification drivers. Run `verify-proofs` to check the proofs themselves.
`hygiene/kio-rs` runs the JavaScript value tests, checks compiler baselines,
runs the all-features test suite with a private copy of each compiler,
verifies the packaged manual and checks six reduced feature sets. This includes
compiling Kio′ without the surface language. Cargo must resolve exactly the
distribution features plus `prime` for the two test binaries. Commit
changes to the crate and manual inputs before checking the source package.

## Check the compiler's integrations

```sh
ci/target/debug/kio-ci test run builtin-docs fmt-canonical-tree lsp-tests rust-output-determinism
```

These checks share the same build with `hygiene/kio-rs` when selected
together. Each reports its own result. `builtin-docs` compares the
compiler's rendered reference with the checked-in guide. Regenerate it
with `kio-ci test snapshots builtin-docs -u` and review the diff.
The formatting
check visits tracked Kio files outside test data and archived backend
examples. It counts parse errors separately. `lsp-tests` runs the editor
protocol tests against the retained Kio executable.
The Rust output check builds the four `rust-output` examples from the
[golden index](../test-data/meta/goldens.toml) twice in fresh directories
and compares the generated `lib.rs` files byte for byte. It needs the
Kio compiler only. It leaves existing package caches and outputs intact.

Run `kio-ci test run docs` to check the README examples and documentation
package. `docs/readme` checks and formats each complete Kio module in its
own directory. `docs/package` runs `kio doc check` and `kio doc fmt --check`
from `docs/`. For the separate documentation fixtures, run
`kio-ci test run kiodoc`.

### Check the optional reports

Run `kio-ci test run smoke-reports` to check the report harnesses.
It checks coverage setup, fuzz status handling and mutation scope.
For each Cargo report tool found on `PATH`, it checks the project's
verified helper. It lists any it skipped. Analysis campaigns run separately.

For coverage, run
`kio-ci toolchain install rust --helpers=cargo:cargo-llvm-cov`.
This also installs the matching Rust `llvm-tools` component.
Use `kio-ci toolchain verify rust --helpers=cargo:cargo-llvm-cov` to
check both without installing anything.

If all three optional helpers are installed, check them together from
the repository root in a POSIX shell.

```sh
(
  runner="$PWD/ci/target/debug/kio-ci"
  activation=$("$runner" toolchain env rust --helpers=cargo:cargo-fuzz,cargo:cargo-mutants,cargo:cargo-llvm-cov --format=sh) || exit 1
  eval "$activation"
  "$runner" test run --no-history smoke-reports
)
```

Each report reserves a new `scratchpad/reports/<report>/run-*/` directory.
Use the path printed by the command to identify its evidence. Explicit
evaluator shard destinations stay outside the checkout.

Use `kio-ci report list` to see available analyses. For example,
`kio-ci report run fuzz --target=lex --timeout=30` builds the lexer
target and gives it 30 seconds to find failing inputs. The build time
is separate. A finding counts as a completed run only if the fuzzer
wrote matching evidence under `scratchpad/reports/fuzz/run-*/lex/`. A failed
build, a missing artifact or a watchdog timeout fails the report.

For mutation testing, `kio-ci report run mutation --scope-self-test`
checks the source inventory without changing any code. A campaign
actually changes code and runs the tests. Only a change the tests catch
or let through gives a test verdict. Report failed builds, timeouts and
interrupted work separately. A shuffled run saves originals before
editing in place. Broad runs and evaluator shards take the same checkout
lock. Each broad run writes results to `mutants.out/` in its evidence
directory. If restoration cannot be verified, the runner prints
the location of those copies and leaves the checkout untouched for review.

Run `kio-ci report run equiv-eval-reachability --self-test` to check
the normalizer analyzer without building Kio. Omit `--self-test` to
measure library tests, the selected goldens and every POC. The report
prints the evidence directory before the build. A failed run leaves
its isolated build there for diagnosis.

Use `kio-ci report run kio-gen-coverage-delta --impls=js --keep-work`
to measure what 500 generated programs add to JavaScript golden coverage.
The report runs the generated batch first. It measures the authored
goldens alone, then adds the generated profiles to the same golden
profiles. Even `--count=0` runs the whole authored suite. For a quick
check of the calculation, run
`kio-ci test run repo-lint/kio-gen-coverage-isolation-selftest`.
The report supports JavaScript and Rust and uses both by default.
It gives LLVM's covered and total line counts for each run. The change
in percentage points uses the counts before rounding.

Both coverage reports print their evidence directory at startup.
For normalizer coverage, follow `golden.log` or `poc.log` during the case
runs. For generator coverage, follow `with-kio-gen-kio-gen.log` or
`baseline-goldens.log`. These logs show progress once a minute and
failures as they happen. Successful checks appear in order at the end.

### Check the scheduler

Run `kio-ci test run scheduler-self-test` to acquire work, Cargo and
compiler slots in a private directory and verify a supervised child.
Run `kio-ci test run scheduler-tests` for the locked scheduler crate tests.
These commands work independently of a compiler or corpus selection.

### Reproduce the compiler portability checks

Use `kio-ci test profile list` to find a workload. For example,
`kio-ci test profile show windows-ci` prints the equivalent command
without looking for compilers. Preview a sample and run it with
the same seed.

```sh
kio-ci test preview --profile=windows-ci --case-seed=review
kio-ci test run --profile=windows-ci --case-seed=review
```

Windows runs the scheduler self-test and crate tests, compiler library
tests, the smoke package and a sample of `golden-compile`. The scheduler
tests cover cancellation of a Windows job and its descendants.

Both platforms draw up to 100 cases from `00_success` before checking
which ones apply. Compiler-only cases run `kio check`, `kio test` or
their declared script through Brush. For the remaining cases, the runner skips those
that need a host script (`NeedsHostScript`) or lack a JavaScript target
(`TargetAbsent`). It builds JavaScript for the rest, running `kio test`
first where applicable. The sweep never executes generated JavaScript.

The runner doesn't replace skipped cases. For example, a draw of 100
with 17 exclusions runs 83 checks. The preview lists each exclusion
and the operation for each runnable case.

Use `--case-coverage=golden-compile:all` to expand the compile sweep.
An explicit global choice such as `--sample-cases=5` replaces inherited
caps. An explicit scope takes priority over that global choice in either
argument order.

The macOS profile runs the same scheduler checks and JavaScript
compile sweep. It includes compiler integration tests, castle contract
checks, five castles on JavaScript, TypeScript, Rust and Swift at their
upper versions, and the LSP checks. It runs all Kiodoc fixtures and
checks the `docs/` tree with `kio doc check` and `kio doc fmt --check`.

```sh
kio-ci test profile show macos-ci
kio-ci test preview --profile=macos-ci --case-seed=review
kio-ci test run --profile=macos-ci --case-seed=review
```

Use `--case-coverage=golden-compile:all` to expand just the compile sweep
while keeping five castles. A host override such as `--impls=rust`
changes the castle runs. The compile sweep keeps JavaScript as its target.

Run `kio-ci test run compiler-library` for the Windows job’s library tests
or `kio-ci test run compiler-tests` for the macOS job’s compiler tests,
including integrations. Both use Cargo’s default features.

Run `kio-ci test run compiler-smoke` to create a fresh package and run
`kio check`, `kio test` and `kio build`. The check compares the compiler’s
reported backends and baselines with the CI catalog and requires an output
directory marked by Kio for each backend. This exercises code generation.
It needs no host toolchains and runs no generated code.

`compiler-smoke` and `golden-compile` share a single default-feature
compiler build when run together. Other suites share one build of `kio` and
`kio-prime` with the [distribution features](../kio-rs/dist/Cargo.toml) plus
`prime`, with default features off. An explicit `KIO_BIN` overrides the
corpus compiler only. The smoke check always builds from the checkout.

### Run generated programs

`generative-tests` generates 200 programs by default. It checks each
Kio′ marker against the original modules. A rejection runs once with
`kio check`. For a valid package, the selected host runs the program.
Its output must match the expected trace. When the host also reports
an integer, `kio test` compares that value with the source expression.

```sh
kio-ci test preview generative-tests --gen-count=24 --gen-seed=2 --impls=js
kio-ci test run generative-tests --gen-count=24 --gen-seed=2 --impls=js
kio-ci test run generative-tests/00_success/prog_000006 --gen-count=24 --gen-seed=2 --impls=js
```

Preview resolves the tools and reports the batch size and seed without
building the generator. To repeat one program, keep the generator seed
and count. The run regenerates the batch and executes the named case.
Use the same checkout and the reported implementation seed to repeat
a host draw. The case sample limit applies to existing fixtures.

### Check formatter comments

Run `kio-ci test run fmt-comment-conservation` to generate eight programs.
The compiler tests insert comments at raw token boundaries. A second
pass adds a numbered comment to every nonempty line after formatting.
Each marker must survive exactly once, in order.

To repeat a batch, use both numbers from the result or failure command.

```sh
kio-ci test run fmt-comment-conservation --gen-count=8 --gen-seed=42
```

Use `test preview` with the same options to see the count and seed
without building tools. A case sample selects existing fixtures and
does not change the size of a generated batch.

### Compare highlighting

`kio-ci test run highlight-agreement` compares the compiler's tokens,
Tree-sitter and TextMate with the stored examples. Put Node.js, npm
and the Tree-sitter CLI on the path. The check builds a fresh parser,
compares its generated files with the checkout and runs the editor
tests against the WebAssembly parser. The first build can download
the WASI SDK.

To compare only the stored token bytes, run
`kio-ci test snapshots highlight-tokens [FILTER...]`. Each filter matches
part of a fixture directory name. With no filters the command visits every
fixture. Add `-u` to update the selected files. If any compiler invocation
fails, the command leaves all snapshots untouched.

### Check a documentation example

Use `kio-ci test list kiodoc` to list the documentation fixtures.
An empty `run.doc-check` runs `kio doc check` at the case root. Brush runs
the full `run.sh` for cases with custom steps. For example, run
`kio-ci test run kiodoc/00_success/accumulate_basic`. The check
compares the status, stdout and diagnostics with the case expectations.
By default each case releases its private compiler cache on completion. Shared
caches remain available to other cases in the run. This check needs
no host compiler.
Use `kio-ci test run docs/package` to check the documentation tree itself.

### Test the editor extension

Run `kio-ci test run vscode-e2e` on Linux with Node.js, npm, Tree-sitter,
Xvfb and the graphical libraries required by VS Code. The first run can
download the editor and the WebAssembly build tools. The check builds
the extension, verifies the server launcher and opens a separate editor
for each of three configurations. These use a mock server, the Kio
compiler from this checkout and a compiler too old to serve the editor.
Use `highlight-agreement` for the separate tokenizer check.

On Unix, `repo-lint/devcontainer-code-cli-selftest` uses local and
Codespaces directory layouts and a simulated server to check that the
attach hook delivers its install request. This check works offline.

Run `kio-ci test run devcontainer-lifecycle` on Linux x64 or ARM64
to check what happens when an editor attaches. It stages VS Code Server
with curl and tar, packages the extension in a separate directory,
runs the checkout's post-attach hook and asks the server to list its
extensions. This uses the development container's Rust and Node.js
tools. If the checkout's tool configuration has changed since the
image was built, run `ci/target/debug/kio-ci toolchain install --minimal`
in the container before testing. The attach hook reuses the launcher
that started the test. It does not need a graphical display.

### Test the website

Run `kio-ci test run website-e2e` to check the examples, build the
site, run the website audit and smoke tests, and exercise the REPL
and history in Firefox. Use the [development tools](../INSTALL.md)
with Node.js, npm, Rust, wasm-pack and mise. The check verifies the pinned
Firefox before starting work. To add it to a minimal installation, run
`kio-ci toolchain install js --helpers=http:kio-firefox`.
For a standalone site build, run `npm run build` in `website/`.

## Install the tool manager

With a built launcher, use `kio-ci toolchain bootstrap` to obtain just
the pinned mise executable. It prints the path on stdout and the selected
store on stderr. A missing copy needs curl and network access. The
command checks the SHA-256 digest before running the binary, including
on reuse. A mismatch stops setup and leaves an existing file untouched.

Use [the shell bootstrap](#run-a-standalone-tool) to build the launcher
itself on a new machine.

## Install host tools

Run `kio-ci toolchain setup` to see the choices offered by the
bootstrap scripts. Enter skips additional installation. In CI or with
redirected streams, setup only prints the commands. Use `toolchain plan`
with the same selection to inspect the versions before installation.

- `toolchain install --core` installs Node, TypeScript, Python, Rust and
  development helpers including Lean, Lake and Verus on Linux and macOS.
  Windows core provides Rust.
- `toolchain install --minimal` prepares the development image and editor.
  On Linux and macOS it includes Node.js, TypeScript, Rust and helpers for
  local builds and linting. Use `--core` to add Python and its type checkers,
  Firefox and the proof tools. Windows uses Rust for both profiles.
- `toolchain install --core --supported-set` adds all development
  backends supported on this OS. Use `--for-tests` separately to add
  baseline versions.
- `toolchain install js --helpers=tree-sitter` installs Node and one
  general helper. For several helpers, separate mise IDs with commas.
  Include the language used by the helper, such as `rust` for Cargo tools.
  `toolchain env`, `verify` and `key` accept the same helper selections.

If a selected check needs a missing managed tool, `test run` shows the
`toolchain install` command before asking for permission in a terminal.
Only `y` or `yes` starts setup. Declining, pressing Enter, running in CI
or redirecting a standard stream leaves the installation untouched and
stops the run. A successful installation is verified before work starts.
Preview never installs tools. Discovery can skip optional backends and
an exact local version still has to be available locally.

You can also choose individual languages. For example, install the pinned
TypeScript checker and its matching Node runtime with

```sh
ci/target/debug/kio-ci toolchain install ts --environment=typescript5_0
```

Omit the environment for development versions. Separate several
languages with commas. You can also choose `--supported-set` for the
supported languages on this OS, or `--portability-set` for the native
portability checks. Linux supports all eight and uses JavaScript,
TypeScript and Rust for portability. Both sets cover these three plus
Swift on macOS and just Rust on Windows. Run `toolchain plan` with the same arguments
first to see the pins and any Linux system packages. Installing those
packages requires administrator access.

To include the versions used in sampled tests, add `--for-tests`.
To target one generation, name a single language and its baseline.
The default endpoint is `upper`. For example, preview both Rust
versions, then check the installed TypeScript floor with

```sh
ci/target/debug/kio-ci toolchain plan rust --baseline=v1_100 --endpoint=both
ci/target/debug/kio-ci toolchain verify ts --baseline=v5_0 --endpoint=lower
```

Use `plan`, `install` and `verify` with the same selection. Each
distinct endpoint runs once. Ordinary JavaScript cases embed QuickJS,
so `--for-tests` includes the current Node host and leaves the Node 14
floor to the explicit Linux x64 host check.

Setup serializes writers to the shared store. It checks the selected
tools and their companions before reporting success. A failure can
leave installed tools in place. Correct the reported problem and rerun
the same command.

The launcher saves an immutable copy of the configuration for each
environment. If you installed the tools through a shell script or
changed the pins since setup, run the launcher's `toolchain install`
once for that selection. Compatible tools already in the store are
reused. Verification and previews never install missing tools. An interactive
`test run` can offer to install them before running checks.

### Test an installation

Use `kio-ci toolchain smoke js,ts` to verify the installed tools and run
a small program with each. Each program must print `42`.

For the release check, build the launcher first. Set `KIO_TOOLCHAINS_ROOT`
to a new absolute path under an existing directory. Run `kio-ci toolchain
test-install RECEIPT_DIR` with a separate absolute directory for evidence.
This downloads the manager, installs the supported tools and runs the
examples. It repeats the installation and examples in the same store and
checks that the selected tools agree. Keep the receipt and command log
even on failure. Use new paths for retries. Reclaim the disposable store
after its last use.

## Inspect host tools

After [building the launcher](#run-a-standalone-tool), try

```sh
ci/target/debug/kio-ci toolchain list js,ts
ci/target/debug/kio-ci toolchain plan ts --environment=typescript5_0
ci/target/debug/kio-ci toolchain key ts --environment=typescript5_0
ci/target/debug/kio-ci toolchain verify ts --environment=typescript5_0
```

`list` shows local versions and paths alongside the baseline requirements.
For scripts, `toolchain list --supported-set --format=ids` prints the
comma-separated language IDs for this platform without probing tools.
The same format accepts `--portability-set` or an explicit list.
Omit the language list to see all backends. The JavaScript listing
distinguishes ordinary QuickJS cases from host checks that use Node.
Use `toolchain list --format=local-ids` to list the backends where
a local host tool matches at least one generation baseline. Use
`--format=ids` to list the selected names without probing the host.

`plan` reads the checkout's pins and locks, including companion tools.
It works before the tools are installed. On Linux it also lists the
system packages needed for Swift and Haskell. `verify` checks the
installation. Both default to this platform's supported development tools.

`key` prints one cache key for the selected tools. It includes the host
platform, store path, environment, locks and provisioning code. Use it
to find a candidate cache, then verify the restored tools before use.

All four commands leave the store unchanged. The three human-readable
reports show its location. Linked worktrees default to the main
worktree's `.toolchains/`. To inspect a separate installation, set
`KIO_TOOLCHAINS_ROOT` to its absolute path.

To run a command in a verified environment, put the language selection
before `--` and the command after it. For example, run

```sh
ci/target/debug/kio-ci exec --toolchain=rust --environment=rust1_100 -- rustc --version
ci/target/debug/kio-ci exec --toolchain=js,ts -- tsc --version
ci/target/debug/kio-ci exec --toolchain=js --helpers=tree-sitter -- tree-sitter --version
```

The command keeps your working directory. Only its process tree receives
the selected environment. Omit `--environment` for development versions.
Use `--helpers` with development tools to activate the same helpers you
selected during installation.

For several commands in one POSIX shell, `kio-ci toolchain env rust --format=sh`
prints shell assignments and unsets. For later GitHub Actions steps,
append `kio-ci toolchain env rust --format=github` output to `GITHUB_ENV`.
A missing value becomes an empty assignment in the workflow file.
Both commands verify the selection first and accept `--environment=ID`.
Use `--portability-set` or `--supported-set` in place of the language
names to export the same tools selected by `toolchain install`.
For one command, `exec` keeps all changes local to the child.

## Run regular goldens

`kio-ci test run goldens` selects every regular case. For a smaller run,
choose a limit per exit-code bucket and a seed. Preview uses the same
selection as run.

```sh
ci/target/debug/kio-ci test preview goldens --impls=js --sample-cases=2 --case-seed=review
ci/target/debug/kio-ci test run goldens --impls=js --sample-cases=2 --case-seed=review
```

`--sample-cases` alone sets a limit of 100 per bucket.
`--case-coverage=goldens:2` selects up to two cases per bucket. The
`kio-prime` and `dyn-load-prime` suites inherit this limit unless you set
their limits separately. A case that only supports other hosts is listed
as excluded. The suite lints every case, including those outside the
sample. Lint checks formatting, dependency copies, the `IS_KIO_PRIME`
marker and compiler warnings where applicable. It may run `kio check` to
collect warnings.

Use the case name to run its required checks. For example, the first
command below tests that the program prints `hello`. The second also lints
the example. The third just lints it and needs no host runner.

```sh
kio-ci test run goldens/00_success/exec_hello_world --impls=js
kio-ci test run goldens/00_success/exec_hello_world --impls=js --also-lint
kio-ci test run goldens/00_success/exec_hello_world --lint-only
```

Add `--compare-kio-prime` to compare the generated files from direct
compilation with those from compiling through Kio′. In `goldens` and
`kio-prime`, [`COMPARE_KIO_PRIME`](../test-data/README.md#compare-compilation-routes)
requires the comparison even for a named case. It runs once per selected
host even if you also pass the flag. The JavaScript compile sweep and
the dynamic loader have separate checks.

A script can exercise a different package,
and a failed test can still leave a buildable package. The suite
checks the original package when it has a matching target and reports
why a comparison was skipped. Direct and dynamic Kio′ suites are separate.

## Run a host example

The runner builds the compiler and host runners for the selected programs.
Preview and listing skip these builds. To check an existing compiler, set
`KIO_BIN` to its path. For a round trip, a direct Kio′ check or a script
that invokes `kio-prime`, put the companion beside the selected `KIO_BIN`
path (even for a symlink) or set `KIO_PRIME_BIN` to its path. The explicit
path takes precedence.
Setting only `KIO_PRIME_BIN` selects that frontend for Kio′ checks and
leaves `kio` on the automatic build path. A missing companion for a custom
`KIO_BIN` fails when needed, even if another `kio-prime` is on `PATH`.

A library marked `run.test-only` needs no build target. This command
checks the laws once and compares the report with `expected.stdout`.

```sh
ci/target/debug/kio-ci test run contrib/example-1
```

For a `run.args` case that expects a compiler error, the check stops at
the failing command. For example, a failed package test must produce the
expected exit code and diagnostics. A case under `90_runtime_exit` must
build successfully and return the expected code from the host program.

A golden with a host-specific `run.sh` runs the entire script under
Brush in a private copy for each selected backend and tool version.
The script receives `KIO_TARGET`, `KIO_BIN` and `KIO_RUNNER`. For example,
this case fetches a local Git dependency, builds it and runs the result.

```sh
ci/target/debug/kio-ci test run goldens/00_success/dep_fetch_git_dependency --impls=js
```

The compile-only sweep excludes host scripts. A script marked
`# ROUTING: case-binary` runs once without a host.

For a single backend you can set `KIO_RUNNER` to a specific executable.
For example, to run the same case in JavaScript and Python, use

```sh
ci/target/debug/kio-ci test run goldens/00_success/exec_hello_world --impls=js,python --all-impls
```

Omit `--all-impls` to draw one applicable backend per case. Omit
`--impls` to discover installed tools, or use `--pinned-impls` to
require the complete pinned pool. Use `--impl-seed=N` with the printed
number to repeat a draw on the same machine. `test preview` shows the
assignments before execution.

Use `--impl-version=both` to check both pinned versions when they differ.
The runner checks each result independently. For JavaScript the runtime
is embedded. TypeScript also uses that runtime after checking the types.

## Select castle programs

Run `kio-ci test run castle-contract-selftest` to check when a castle
needs an `input.stdin` file. The probe uses a temporary example and
requires no host toolchain.

A castle is a larger integration program. List the programs with
`kio-ci test list castles`. Choose one by name or use `castles` to
sample ten by default. For every selected backend, compare the direct
output with the output obtained by compiling the emitted Kio′ with
the [selected `kio-prime` frontend](#run-a-host-example).

For example, preview five programs on each of two backends and run
the same selection.

```sh
ci/target/debug/kio-ci test preview castles --sample-cases=5 --case-seed=review --impls=js,ts --all-impls
ci/target/debug/kio-ci test run castles --sample-cases=5 --case-seed=review --impls=js,ts --all-impls
```

The case seed fixes the programs. Include `--impl-seed` to repeat a
random tool or backend draw. Set `--case-coverage=castles:5` to limit
only castles in a request that also selects `golden-compile`.
Every castle in the group gets a source check, including those outside
the sample. This refreshes dependencies, checks formatting, compares
regenerated dependency trees with Git and verifies `IS_KIO_PRIME` with
the independent Kio′ parser. To lint just
one castle, use `kio-ci test run castles/edit_distance_audit --lint-only`.
The runner verifies the diagnostics for each original
package, even outside the sample. For emitted Kio′ it checks only
operational warnings. A source-only run needs the full compiler. It does
not need `kio-prime` or a host runner.

## Check generated host code

Run `kio-ci test run emissions/python/return_path_binder_hygiene --impls=python`
to build the example and exercise its Python client. Each case runs its
own `run.sh` through Brush in a private copy. JavaScript clients use Node
and Python clients need both mypy and Pyright. These checks exercise
generated host code independently of the protocol runner. A [host client](../test-data/emissions/README.md#host_interface)
can compare ordinary and checked builds of the same package in one case.

Use `kio-ci test run emissions --case-coverage=emissions:sample --case-seed=review`
to run one script per available backend. Use `--impls=js,ts` to select
just those two buckets. All cases in the selected buckets still get
format and warning checks. Use `--lint-only` with a case name to repeat
just those checks. Omit the case limit to run every script.

### Check a generation baseline

Run one fixed host program against freshly generated code. Choose a
backend and generation from the list. Preview shows the host program
and pinned environments without installing or running them.

```sh
ci/target/debug/kio-ci test list baseline
ci/target/debug/kio-ci test preview baseline/ts/v5_0
ci/target/debug/kio-ci test run baseline/ts/v5_0
ci/target/debug/kio-ci test run baseline/js/es2020/upper
```

Run one path at a time. The default covers both distinct endpoints.
Append `/lower` or `/upper` to check one. The JavaScript host uses
Node. Its lower endpoint requires Linux x64 and is reserved for this
offline example. Ordinary JavaScript goldens use embedded QuickJS.
These examples check specific host interactions. They do not measure
compatibility of every program a previous compiler generated.

## Check proof-of-concept packages

Run `kio-ci test run poc/option --impls=js` to check the library and
run its demo. The script runs in a private copy. The runner also compares
the library’s direct output with its output through Kio′. For TypeScript
and Python it checks the declarations of each package in the build,
including the demo.

Use `poc` to run all the examples. To sample two, use
`kio-ci test run poc --case-coverage=poc:2 --case-seed=review --impls=js`.
The suite still lints every package. To lint one package without running
its demo, use `kio-ci test run poc/option --lint-only`.

## Check contributed examples

For contributions already reviewed and merged into the repository, try

```sh
ci/target/debug/kio-ci test preview contrib --all-cases --pinned-impls --all-impls
ci/target/debug/kio-ci test run contrib/example-0 --impls=js
ci/target/debug/kio-ci test run contrib/example-1
```

The runner validates the file layout of every contribution before
selecting cases. The default sample includes up to ten cases, plus any
`KNOWN_FAILING` reproducers outside the draw. Set `--case-coverage=contrib:3`
to sample three. An exact name runs only that case.

Programs and host scripts use the upper test environment for each
chosen backend. A library must include at least one `equiv` law and
record the expected `kio test` report. Every ordinary case retains formatting, Kio′
marker and warning checks. A reproducer skips those checks and must
still fail. For a library reproducer, `kio test` itself must fail. An
outdated `expected.stdout` after a successful test is an error in the
case. When the bug is fixed, remove the stale marker.

Custom scripts run in Brush with a private copy of the case. They can
run arbitrary commands. For pull requests, use the maintainer approval
process in the [contribution guide](../test-data/contrib/README.md).

## Check a TypeScript example

With both pinned TypeScript versions installed, run

```sh
ci/target/debug/kio-ci test run goldens/00_success/exec_hello_world --impls=ts --impl-version=both
```

The runner builds the example once, checks its declarations with each
selected TypeScript compiler and runs its JavaScript in QuickJS. Use
`test preview` with the same arguments to inspect the versions first.

## Check Python declarations

Select `--impls=python` with the Python runner. The check reads the
package namespace from the compiler, verifies that the stub package
exports every declaration shard and runs Pyright in strict mode at the
generated Python language version. For example, with `KIO_RUNNER` unset,
check a library without executing a host program.

```sh
ci/target/debug/kio-ci test run goldens/00_success/build_alias_body_qualified_newtype_identity --impls=python,ts --all-impls
```

Both Python and TypeScript check declarations for libraries and programs.
A program runs after its declarations pass.

Run `kio-ci test run python-stub-selftest` to check the declaration
layout independently. Pyright and the pinned mypy must accept a client
whose types refer to each other across files and reject an assignment
with the wrong type argument. Pyright also checks a protocol and a
typed dictionary with 800 members each. Python imports the runtime
modules alongside their declarations.

## Clean a checkout

Run `kio-ci clean` for a read-only overview. Stop other builds and editors
using these directories first. CI commands in the checkout coordinate with
cleanup. A standalone Cargo or npm process does not participate.

```sh
kio-ci clean build --dry-run
kio-ci clean cases --dry-run
kio-ci cache clear cases --dry-run
```

Omit `--dry-run` to apply a selection. To do both, use
`kio-ci clean build cases`. This runs the case operations while the compiler
is still available. To inspect fixture outputs, CI looks for a compatible
`kio` in the checkout's debug, release and test builds, then on `PATH`.
Set `KIO_BIN` to choose one explicitly. If none is available, interactive
cleanup offers to build one. Press Enter to decline. Previews and
noninteractive cleanup never start a build.

- `build` removes ordinary Cargo profiles, the CI compiler builds under
  `kio-rs/target/kio-corpus-tools/`, the two generated manual files,
  local npm installs, generated editor assets, site output, published
  loader drivers and the default Lean import cache. It keeps the
  running launcher, distribution workspace, release bundles and custom
  target directories. Back up anything you added to disposable build trees.
- `cases` uses the corpus index and the compiler's package declarations.
  It runs `kio clean build`, `kio clean doc` and `kio cache clear pkg` for
  private outputs below each fixture package's `out/`. It checks ownership
  and refuses tracked files, links in the selected paths and nested Git
  repositories. If an output lacks ownership information, cleanup reports
  the retained selection and returns a nonzero status. Inspect it separately.
- `cache clear cases` clears only the private package caches. Cache directory
  sizes include files that the package cache manager may keep. Byte counts
  measure files, so shared storage and hard links can affect the space freed.

These commands leave scratchpad files, installed toolchains, shared Git
downloads and [shared runner caches](#inspect-shared-runner-caches) alone.

## Clearing shared downloads

Run `kio-ci cache info downloads` to see the paths and sizes. Use
`kio-ci cache clear downloads --dry-run` to preview removal. Stop builds
using the store, then omit `--dry-run` to remove the downloads.

This clears reusable archives and unpacked crate sources in the project
tool store, plus the VS Code Server archives for devcontainer checks in
the user’s Kio cache. The next build or setup may need network access.
Installed compilers, the verified GHCup catalog, personal package manager
stores and shared Git dependencies stay in place.

## Removing installed tools

`kio-ci toolchain list --installed` shows exact names, sizes and paths in
the shared tool store. Preview a selection before removing it.

```sh
kio-ci toolchain uninstall --obsolete --dry-run
kio-ci toolchain uninstall swift@6.3.3 --dry-run
kio-ci toolchain uninstall swift --dry-run
```

`--obsolete` keeps the versions this checkout needs, including optional
helpers, test versions and the Rust compiler required by Verus. The preview
names other worktrees that may need to reinstall a tool. To keep their pins
as well, add `--keep-worktree-pins`. A tool name selects all its installed
versions. Use `--all` to remove every managed version, including the
bootstrap manager.

Omit `--dry-run` to proceed without a prompt. Stop independent builds
first. Removal checks for active CI commands in linked worktrees and
concurrent setup. If a manager fails, inspect the remaining versions before
retrying. Use `kio-ci toolchain install` with the original selection to
restore tools. This can require a download.

System installations, personal tools and external helper stores stay in
place. The inventory identifies other files that remain in the store,
including older installations without a known removal method. File sizes
can exceed the disk space recovered when files share storage.

## Inspect shared runner caches

Ordinary Rust, Go, Java, Swift and Haskell runs reuse compiled host
artifacts across invocations. The store separates suites, backends,
generation baselines, environments and versions. Generated programs
use the `kio-gen` suite directory. Hermeticity and cold-versus-warm
checks always use their own empty directories.

Use `--cache-base=DIR` on `test run` to supply the cache directory for
one suite. Use the same directory for inspection. For example, in a
clean checkout with Rust available, run the first command twice.

```sh
kio-ci test run goldens/00_success/exec_smoke --impls=rust --cache-base=target/runner-smoke
kio-ci cache info --suite=goldens --backend=rust --cache-base=target/runner-smoke
```

Use `kio-ci cache info` to see which suites and backends have files.
For example, inspect the golden suite or print one backend directory.

```sh
kio-ci cache info --suite=goldens
kio-ci cache path --suite=goldens --backend=rust
```

The inspection commands are read-only. They use `$XDG_CACHE_HOME/kio/<suite>/`
or `~/.cache/kio/<suite>/`. For a custom suite directory, add
`--cache-base=DIR` to the command with `--suite`. Sibling checkouts can
use the same files. Before removing a cache, use `kio-ci cache path`
to locate it and check that no runner in any checkout is using it.

Sizes sum regular file lengths. Rust libraries and compiled drivers
have separate totals. Other files include metadata, incomplete writes
and unrecognized entries. Links are skipped. Package caches, shared
dependency downloads, logs and private test directories have separate
owners.

When a runner exceeds its size budget it tries to evict the least
recently used entries first. It skips unrecognized directories, staging
files, links and busy entries. A driver stays in use until it exits,
a library until linking finishes and a Java archive until extraction
finishes. The cache can stay over budget while entries are busy.

### Reclaim runner artifacts

Select `runners` to cover all suites and backends in the shared store.
For a narrower selection, name one suite and backend. Use the same
`--cache-base=DIR` as for inspection if the suite uses a custom cache.
Preview the operation first.

```sh
kio-ci cache clear runners --dry-run
kio-ci cache gc --suite=goldens --backend=rust --dry-run
kio-ci cache clear --suite=goldens --backend=rust --dry-run
```

`gc` trims each toolchain partition to its runner budget. The default
is 8 GiB. Set `KIO_TEST_RUNNER_BUILD_CACHE_SIZE` to a positive byte
count or use a binary suffix such as `2G`. `clear` selects all eligible
entries regardless of size.

Omit `--dry-run` to act. Both modes check the same files and locks.
The totals can change between runs. Status 1 means some selected entries
were busy, changed or unavailable. Entries from older runners without
the access lock stay in place. The command leaves unrelated files,
dependency downloads and build logs alone.

## Check runner cache behavior

Run `kio-ci test run runner-cache-hermeticity` to build and execute
the `cache-isolation` example from the [golden index](../test-data/meta/goldens.toml)
with each available cache-backed runner.
Each runner starts with an empty artifact cache and a separate, empty
`XDG_CACHE_HOME`. It must publish a nonempty artifact under its cache key and leave no
files in the second directory. The check needs at least one compatible toolchain.
It detects writes by tools that honor `XDG_CACHE_HOME`.

For a `run.args` program marked `CACHE_HIT_ON_RERUN`, each cache-backed
runner also executes twice with a private cache. The first invocation
must publish an artifact. After a rebuild, the second must return the
same status and identical output on both streams. For example, run

```sh
ci/target/debug/kio-ci test run goldens/00_success/exec_rlib_cache_warm_hit --impls=rust
```

For a non-Prime golden marked `WARM_REBUILD_STABLE` the runner also
compares two `kio check` runs in a private package copy. The first
starts with an empty package cache. The second must produce the same
exit status and the same bytes on each output stream. Try it with

```sh
ci/target/debug/kio-ci test run goldens/15_macro_error/warm_recheck_user_macro_diagnostic
```

## Scheduling history

Start with `kio-ci test run CHECK...`. The runner chooses a worker count
and the shared compiler queue responds to load. For a diagnostic run,
`--jobs=4` limits this run to four workers. Other runs can use the
remaining work slots.

Linked worktrees on one machine share the queue in the primary checkout
under `scratchpad/ci/<machine>/scheduler/`. The queue must remain available
while any participant is active. If the primary checkout is unavailable
or read-only, set `KIO_CI_SCHEDULE_DIR` to the same writable directory
for every participant. Let active jobs finish before changing locations.
Each checkout keeps its own timing history.

To change the shared limit when starting a run, pass
`--scheduler-compiler-jobs=N`. Omit the flag to leave the current setting
alone. Both job flags appear in the commands printed for failed checks.

To inspect or change the limit from another terminal or worktree, run

```sh
kio-ci scheduler status
kio-ci scheduler set --compiler-jobs=2
kio-ci scheduler set --compiler-jobs=auto
```

Status shows active and waiting compiler requests. A new limit replaces
the previous setting. Running compilers finish normally. A lower limit
blocks new starts until enough compilers finish. A producer's own lower
cap still applies. `auto` restores the default, which adjusts admissions
to CPU and memory pressure. This does not change how many children a
single Cargo invocation can start.

An idle queue rejects changes. A setting lasts through gaps between
compiler requests while a test run is alive. It expires when the last
test run and compiler request exit. Live test runs report changes they
observe on standard error. A run spanning multiple settings leaves no
timing record for later runs.

The default `--memory=auto` uses the memory visible to the scheduler.
Use `--memory=low` to request a smaller working set or `--memory=normal`
to keep the usual build settings. If memory readings are unavailable,
`auto` uses the normal settings.

For `hygiene/kio-rs`, compiling the optimized tests can use more memory
than running them. On machines with at most 8 GiB of memory, `auto` uses
Cargo’s ordinary test profile. The `low` setting uses that profile on any
machine. Otherwise the runner optimizes only `kio-lang` at level 2.
Both builds enable debug assertions and overflow checks. The compiler
used by the corpus stays optimized.

The runner reports the selected profile when the checks start. The choice
depends on total capacity so a busy machine can reuse its build. Available
memory determines how many Cargo jobs can run together. For this test
build, `auto` reserves 10% of system memory and budgets 5 GiB per job,
allowing at least one job. It requests one under pressure, as does `low`.
An existing `CARGO_BUILD_JOBS` or inherited jobserver takes precedence.

The Java runner can use Serial GC for `javac` on HotSpot. This setting
does not apply to compilers invoked directly by host scripts. In `auto`
mode it requests this under pressure or with at most 10% free. It leaves the
program's runtime JVM alone. Existing JVM options or an unrecognized JDK
keep the compiler settings unchanged. Check the reported choice in
`test preview` or `test run`. Other runners keep their normal settings.
This option imposes no memory cap and changes no test selection.

Parallel runs give the first places to compiler tests and selected
cases marked `"duration":"long"` in [scheduling.json](../test-data/README.md).
Within each group the runner starts unusually long jobs early when
previous runs identify them.

For compiler tests and cases marked `"memory":"high"`, the runner uses a
recent local peak when available. Without one, it allows one such start
per memory reading. While another job is running, it starts such a job
only if at least 20% of memory is available. It checks again after 250 milliseconds.
If the system cannot report memory, dispatch follows the queue order.
Duration and memory hints are independent.

When a host script builds the dynamic loader, the runner initially
reserves 1.75 GiB, or 6 GiB for Haskell. These [estimates](../evidence/ci-performance.md#dynamic-loader-memory)
apply even with `--no-history`. A higher local peak increases the
reservation immediately. After two matching runs with measurements,
the largest recent peak replaces the estimate. A garbage collector
can retain spare heap space, so a peak can exceed what the job needs.

If a job's reservation would exceed available memory alongside
active jobs, the runner can start a smaller job in the same group
first. With no headroom or under memory pressure, workers wait before
overlapping more jobs, even on a first run without measurements.
They check again as work finishes and while waiting. A single job can
always proceed. Every selected check still runs, and results keep
their original order. Serial runs keep their original order.

Local records store measured time and memory under the same job key.
A script contributes one duration for the whole script, including its
children. Concurrent commands in a pipeline contribute to the same
memory sample.

When two jobs share a setup step, only the job that runs it records
its cost for scheduling (`us`). Both jobs record how long they occupied
a worker (`observations.jobs`, in microseconds under `occupied_us`).
This lets the runner estimate when a waiting worker will become free
without counting the setup twice when it decides what to start first.

Each job also records direct permit waits in microseconds (`queue_us`),
successful memory readings (`samples`) and the highest sampled
process-tree usage (`peak_bytes`). Waits in separate child
schedulers may be included in elapsed time. Short jobs can finish
between samples. A missing peak means unknown. Shared pages can count
more than once. These estimates help order work and provide no
guarantee against memory exhaustion.

Pass `--no-history` to `kio-ci test run` for a controlled comparison or
to leave local timing records untouched. This also works on a first run.
It leaves compiler caches and live resource limits in effect.

### Scheduler statistics

GitHub Actions runs `kio-ci test run` with `--scheduler-stats --no-history`.
Use the same flags locally to print a summary on standard error without
reading or saving scheduling history. The summary also appears on a
failed run or with `--no-live`.

- **Preparation** covers setup before workers start, including the
  compiler and runner builds. **Checks** includes isolated retries.
- **Workers** shows the combined time spent on assigned checks.
  Divide it by the elapsed time for checks to get average occupancy.
  An occupied worker can be waiting. The summary gives the part spent
  waiting directly for permits and how much of that was for compilers.
  A wait inside a child process cannot be distinguished from its other
  work here. These times can overlap across workers.
- **Memory** shows the share of valid samples under pressure and the
  lowest available percentage during checks. The runner samples every
  five seconds. Short runs may have no reading.
- **Peak** identifies the largest sampled process tree when a reading
  exists. **Finished last** shows how long the last worker ran alone
  in a parallel run with complete measurements. **CPU** describes
  system activity, including other programs.

With `--scheduler-stats --keep-logs=DIR`, each `TIMING` line in
`DIR/run.log` gives a successful first attempt as JSON. Look up the
check by `id`. The `long` and `high_memory` fields show the hints in
effect. Times are in microseconds. Add `occupied_us` to `start_us`
for the finish time relative to dispatch. A job that waits for shared
work can have a `null` value for `service_us`. `queue_us` measures
direct permit waits. Check `samples` before comparing `peak_bytes`.
These logs work with `--no-history` and never train future runs.

Compare the same workload and tool versions on the same kind of runner.
Check cache hits before attributing a change in preparation time to
scheduling. High occupancy alone says little about CPU use.

### Follow a run

In a terminal, `kio-ci test run` updates one line each second. It shows
how many checks have finished, how many are active and which has been
running longest. Failures stay on screen. For up to eight checks you
also see each success. Larger runs end with totals and, on failure,
[commands to repeat the failed checks](#repeat-failures).

Use `--detailed` to see every start and result as it happens. Starts
include seconds since the run began. Progress, starts and failures go
to standard error, along with the final counts and retry commands.
Successful results go to standard output. For a short summary, read
standard error and check the exit status. Use [saved logs](#keep-run-logs)
to look up an individual result. Add `--scheduler-stats` for timings.

Redirecting either stream, setting `NO_COLOR` or `CI`, or using
`TERM=dumb` disables live redraws. In this mode the default final report
lists each success in check order. Progress updates appear every five
seconds on a terminal or once a minute when standard error is redirected.
Choose `--no-live` instead of `--detailed` to defer results until the end.

### Time remaining

The runner prints the selection before preparing the compiler and host
runners. A long build or a wait for a permit shows up as preparation.
No check has started yet. Preparation counts toward total run time.
The estimate uses only work after dispatch.

Live progress includes an approximate range when every selected job has
at least three matching worker times and enough work has finished to estimate
throughput. A long job can determine the finish even when most checks are
done. The estimate disappears if a job runs longer than its previous
range, a check fails or a retry becomes necessary. Counts and elapsed
time remain available on a first run and with `--no-history`.

If the runner saved the estimate, open the completed run's JSON file
under `scratchpad/ci/<machine>/scheduling/`. A failure to save history
doesn't change the test result. In `observations`, compare
`elapsed_ms` with the first and last predicted finish windows. All
times start at dispatch, after compiler preparation. With only one
prediction, only `first` is populated. A steady countdown leaves
`max_shift_ms` and `total_shift_ms` at zero. Both track changes to
the predicted finish midpoint.

The runner samples every five seconds, even with redirected output.
Check the sample counts before interpreting the lowest available memory
percentage, the number of constrained samples or the highest observed
CPU utilization between samples. Readings describe the system visible
to the runner. In a VM, they cannot show how busy the physical host is.
Unavailable readings stay unknown. `--no-history` disables persistent
scheduling history. Explicit statistics and retained logs still work.

### When a compiler cannot start

If the OS refuses a launch for lack of memory, the runner can retry
an independent frontend check once. It finishes the parallel work
first, then runs deferred checks one at a time with the original
selection and tools. A successful retry counts as a pass and is
marked as recovered. The report keeps the original reason either way.

A serial run has no lower concurrency to try. A check that already
ran a subprocess, depends on shared preparation, requests a fetch or
compares warm and cold results is also ineligible. A killed child,
exit 137 or an error message alone never triggers this retry.

## Keep run logs

Add `--keep-logs` to `kio-ci test run` to keep a new run directory on
the machine doing the work. Use `--keep-logs=DIR` to choose a new or
empty directory instead. The runner prints its location.

Follow `run.log` for the process ID, Git revision when available,
replay command, starts and results. The numbered files in `checks/`
contain each completed check's result and diagnostics. After the run,
`exit` contains 0 for success, 1 for failed checks or 2 for a runner
error. A missing file means the run has no confirmed outcome.
Retry commands request fresh logs. Temporary work is cleaned separately.

### Inspect case output

Run `kio-ci test run goldens/00_success/exec_hello_world --impls=js --show-output`
to inspect the exit status and the bytes compared with the expected files.
The runner prints both streams to the terminal on stderr after each execution,
including successful ones. Byte counts exclude any newline added
for display. When a case runs under more than one
external toolchain, each comparison identifies its version.

This option runs one job at a time in case order. It preserves every
comparison. Choose at least one case with expected output and omit `--no-live`.

### Refresh expected output

After an intentional change, name each case to update. For a host program,
select one host and one version. For example, run
`kio-ci test update-expected goldens/00_success/exec_hello_world --impls=js`.
Review the diff, then use `kio-ci test run` to check the new expectations
on all applicable hosts.

The command records stdout and exact stderr. It preserves stderr patterns
and ignore markers. Check the exit category before refreshing a case.
An unexpected exit, a failed pattern or another failed check prevents
the whole batch from writing. Generated programs and contributed
reproducers have separate owners and cannot be refreshed here.

### Maintain case sources

Run `kio-ci test update-sources goldens/00_success/exec_hello_world` to
format a named case, fetch its materialized dependencies and bring its
`IS_KIO_PRIME` marker into agreement with the independent parser.
You can name several cases in `goldens`, `castles`, `poc` or `emissions`.
Each uses the same exemptions as its source check. Review the diff before
running the cases. Expected output files stay untouched.

Use `kio-ci test update-sources --committed-deps` to refresh just the
dependency trees declared by committed manifests under `test-data/`.
The runner orders local dependencies before their consumers and rejects
cycles before fetching. Review the resulting files. Once committed,
`kio-ci test run repo-lint/dep-materialization` checks that the required
trees are tracked and visible to Git.

### Inspect a failed script

When a script exits unsuccessfully and the check fails, look for the
last unsuccessful external command and its process status. A script may
have handled that failure before encountering another one. The runner
keeps this detail separate from the script's stdout and stderr.

Add `--keep-failed` to `kio-ci test run` to retain a scripted case when
its verdict fails. Open the path printed after `Retained case`. The
`test-data/` directory mirrors the case and its local dependencies, `tmp/` holds temporary files
and `typed/` may contain a private compiler cache. An expected rejection
that matches its diagnostic is a pass and leaves no copy. The option
does not affect ordinary builds, shared caches or log retention.

## Repeat failures

Copy the retry commands from the end of `kio-ci test run` into a POSIX
shell or Git Bash. Keep the same checkout and tool paths. Each command
groups failures that can run together. If all checks failed, the runner
prints the original command once and includes any generated seed.
Use the original arguments and printed seeds to repeat a wider sample.

## Verify an unpacked release binary

Use this check on the executable from a native distribution archive.
For example, after unpacking the Linux x86-64 archive for version 0.3.6, run

```sh
kio-ci verify-release-binary ./kio-x86_64-unknown-linux-musl/kio --expected-version=0.3.6
```

On Windows pass the path to `kio.exe`. The verifier never builds a
compiler or consults `KIO_BIN`. It reuses the shared compiler from this
checkout's tests. If that build is missing or stale, run
`kio-ci test run builtin-docs` with scheduling enabled to produce and
exercise the pair. A cold build can be expensive.

The shared build writes `kio-ci-build.json` beside `kio` under
`kio-rs/target/kio-corpus-tools/compilers/debug/`. Keep both until
verification finishes. [Build cleanup](#clean-a-checkout) removes both.
The receipt identifies the executable by SHA-256 and records its build
revision, version, compiler and manual inputs and resolved features.
Consolidation or a version-only change can preserve a valid comparison.
The candidate must report the exact release version. The tested compiler
can have that base version or precede it by one patch, minor or major
increment with lower components reset.

Check the printed versions, hashes, platform, revisions and feature sets.
The local check uses Cargo's resolutions from the CI build. Hosted release
preparation also checks the distribution graph for the archive's musl target.
A pass requires matching root and command help, including documentation
links for each compiler's own version. The verifier initializes separate
greeting packages, checks them and emits Kio′ without caching. It compares
exit status, both streams and generated files, then removes its scratch
directories. Save the output and elapsed time alongside the archive
checksum. A failure blocks release preparation.

## Prepare the source crate

Use `ci/target/debug/kio-ci exec package-kio package --locked` from the
checkout to package `kio-lang`. The helper builds the offline manual,
checks Cargo's file list and rejects uncommitted changes to package or
manual sources. It passes `--allow-dirty` to Cargo for the two generated
manual files. Supplying that flag yourself leaves the checks enabled.

The release workflow runs `exec package-kio publish --dry-run --locked`
during preparation. Only the separate publication job omits `--dry-run`.

## Run a standalone tool

From the repository root, run `sh ci/bootstrap.sh` or, in PowerShell 7 on
Windows, `.\ci\bootstrap.ps1` to install the pinned
Rust toolchain if needed and build the launcher. The command prints the
path to the executable. See [installation](../INSTALL.md#choose-a-setup-path).

With Rust already available, these commands build the launcher and
exercise the shared compiler scheduler without running a test suite.

```sh
cargo build --locked --manifest-path ci/Cargo.toml --bin kio-ci
ci/target/debug/kio-ci exec cargo --version
ci/target/debug/kio-ci exec wasm-pack --version
KIO_BIN="$PWD/kio-rs/target/debug/kio" ci/target/debug/kio-ci exec kio --version
```

The last command needs a built Kio executable. On Windows, include
`.exe` in its path. Omit `KIO_BIN` to select `kio` on PATH. The launcher
preserves your working directory and passes all arguments after the tool
name through to the tool. Linked worktrees share compiler capacity.

Use a regular shell for commands that start a long-lived session, such as
`kio check --linger`. A worker can retain a compiler slot until it exits.

When total memory is at most 8 GiB, scheduled Cargo commands also wait for
the shared Cargo permit used to build the compiler for tests. Both
`kio-ci exec cargo` and `kio-ci exec --toolchain=rust -- cargo` do this.
The permit covers the whole invocation. On larger machines or when
capacity is unknown, set `KIO_CI_SERIALIZE_CARGO=1` to opt in.

Run `kio-ci watch-builds` to keep the ordinary `kio-rs` debug binaries
warm while editing. It polls Rust source files, the manifest, the lockfile
and `build.rs` every second and waits two seconds after an edit. Adjust
these intervals with `--poll=SECONDS` and `--debounce=SECONDS`. A new
edit cancels a stale build. Removing the crate stops the watcher.
Use `--once` for one immediate build and its exit status. The watcher
does not run tests or prepare the separate corpus compilers.

To schedule a build that calls several tools, put `--` before the
program. From `website/`, run `../ci/target/debug/kio-ci exec -- npm run build`
(use `npm.cmd` on Windows). This reserves compiler capacity for the whole
build. You can also run `npm run build` directly without the launcher.
