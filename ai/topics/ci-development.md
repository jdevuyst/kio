# Changing CI

Read the [CI design](../../ci/DESIGN.md) before proposing or changing CI.
Identify the principles the change affects and how to verify them. The
approval rule in [AGENTS.md](../../AGENTS.md#universal-rules) protects the
whole document, including departures in code or workflows.
Use the [CI guide](../../ci/README.md) for the contributor's entry points.

Start with what a contributor or an agent needs to do. Follow the change
from its entry points through selection, execution, results and cleanup.
Check local and hosted callers, including indirect calls from skills.
Use [local CI](local-ci.md) for run behavior, [testing strategy](../../TESTING.md)
for required coverage and [local tools](local-tools.md) for provisioning
and script portability.

Follow the [cleanup registration rule](cleanup.md#registration) for every
retained output. Match the producer's inventory in the [checkout cleanup
commands](../../ci/README.md#clean-a-checkout). CI asks `kio debug package-paths`
for package declarations and calls the compiler's own cleanup commands.
Keep traversal, path checks and previews aligned with the corresponding
write operation.

## Replace superseded interfaces

`kio-ci` does not require backward compatibility. When changing a command,
flag, environment variable, output or stored format, remove the superseded
interface and update callers, workflows, examples, tests and agent guidance
in the same change. Include generated commands such as rerun suggestions.
Do not add aliases, fallback readers or migration code solely to keep older
callers working.

Treat unrecognized data as untrusted. Ignore unusable cache entries and
preserve files whose ownership cannot be established. Keep the supported
platforms, toolchains and test coverage intact. This policy applies only to
`kio-ci`.

## Design command output

Apply the [CI output standard](../../ci/DESIGN.md#make-ci-useful-to-people-and-automation)
to every subcommand. Follow the same terminal conventions as `kio` while
keeping their implementations independent. Check a real terminal, redirected
streams, `NO_COLOR` and `TERM=dumb`. Review the plain output as carefully
as the styled version. Keep progress and diagnostics out of data streams
such as shell exports. Show how automation can retain detailed updates.
Update the caller, guide and [output audit](../skills/audit-cli-output/SKILL.md)
when the way to request those details changes.

## Check the dependency boundary

Follow [Keep CI independent](../../ci/DESIGN.md#keep-ci-independent) in both
directions. Before sharing code, decide which component owns it. Put tests
that import that component beside it. Have CI invoke the component's own
test command. A program under test can consume arguments, environment
settings and files supplied by CI without reaching into CI to find them.

Check manifests, build scripts, source inclusions, module imports, links
and generated inputs. Inspect subprocesses and checkout detection too.
A product should neither start CI nor need a CI file to recognize its
source tree. Keep scheduler and toolchain coordination with the calling
automation. Launching a build under a scheduler must leave the product
usable outside that scheduler.

Register checks for the standard run by default. Mark a smaller alternative
as focused when a standard check already covers it. State platform requirements
at registration. Test the printed expansion of each profile and compare it
with the same explicit arguments, including suite filters, exclusions and
replacement case or host policies. Use preview for broad comparisons.

Keep every check and report module reachable. The inventory test reads
the module declarations under `ci/src/checks`, `ci/src/reports` and
their associated test directories. Put standalone helper programs in
`ci/tests/support/`. Run `kio-ci exec cargo test --manifest-path ci/Cargo.toml --test inventory`
to detect files that Cargo would silently ignore. The launcher tests
also check for ambiguous paths and focused checks missing from the
portability profiles.

Use `kio-ci test run host-docs-snippets/HOST` for a single host guide.
Exercise all eight pages when changing extraction or compiler admission.
Keep the contacts package separate, compare its source to the shared
fixture and run the displayed client against its own generated files.
Verify that a changed example fails. Resolve required host tools and
helpers before scheduling a guide, its controls or the Python stub check.
Reuse the selected installation in the worker. If no local tool qualifies,
use the same verified installation offer as the other required checks.
Check the reported coverage separately for pages with optional tools.

Decide which tools belong in each setup profile separately from which
checks belong in a standard run. Keep a tool used only by a specialized
check out of minimal setup when contributors can add it on demand. Include
its system dependencies in that decision. Moving a tool out of a profile
must not silently drop the check. Document how to run a smaller selection
and what it omits.

When adding a check or changing a tool's installation profile, trace every
use, including subprocesses. Register required managed tools with the
planner. Before scheduling, verify the managed tools required by the
selected checks. If any are missing, show the exact install command. In an
interactive terminal, offer to install them and default to no. On refusal,
with any stream redirected or in CI, fail before starting any checks.
After consent, use the shared installer, verify again and pass the verified
environment to the workers. Keep prompts and tool installation out of
workers and previews. Preserve optional host discovery. Exercise the
missing-tool cases in the [installation audit](../skills/audit-install/SKILL.md).

For `kio-ci test run verify-proofs`, pass the retained `kio` and `kio-prime`
binaries from the same build to the standalone verification suite. Keep
corpus overrides out of this check. Exercise both the independent command
and the runner when changing compiler selection or proof provisioning.

For [generated programs](../../ci/README.md#run-generated-programs),
verify the complete set of numbered programs before narrowing a rerun.
Check the Kio′ marker on the generated source before adding an observation.
Check the protocol written by [the generator](../../ci/infra/kio-gen-rs/src/emit.rs)
against the [runner’s observation check](../../ci/src/checks/generated/observation.rs).
Keep the trace and integer comparison aligned. Verify
each selected version against the original source. A new generator action
needs a matching execution path and a failure witness.

Keep the [formatter comment check](../../ci/README.md#check-formatter-comments)
independent of compiler internals. Run the compiler's raw lexer tests
against the same generated directory and seed as the CLI probe. Only
the initial formatting pass can skip a parse error. A batch with no
formattable source must fail. Preserve both generator arguments when
narrowing a rerun to this check.

Keep the [editor check](../../ci/README.md#test-the-editor-extension)
on native Linux when verifying the launched compiler's identity. Run the
acceptance driver against the retained compiler before the three editor
launches. Let Xvfb choose the display and report readiness. Keep its
owner thread alive until all launches finish. Retire the server even
when a launch fails. A platform exclusion supplies no runtime evidence.

The [highlighting test](../../tools/highlight-agreement-js/check.mjs) imports
the editor modules it exercises. Keep it alongside the editor tools. CI
passes the corpus, parser, grammar and compiler paths to the test command.
Run [the native check](../../ci/README.md#compare-highlighting) to compare
all three tokenizers and the stored token snapshots. Verify both grammar
projections before generating the parser. Compare every generated file
before compiling it to WebAssembly. Keep the driver and its imports in
the editor tools. Keep explicit regeneration in `kio-ci test snapshots`.
The editor gate uses each compiler dump once for both snapshot and grammar
checks. Regeneration must compare exact bytes by default and finish rendering
every selected file successfully before replacing any references with `-u`.

Run the [website job](../../ci/README.md#test-the-website) from CI. The [website test](../../ci/tests/checks/website.rs)
checks the actual command order and stops on a failed prerequisite.
The [version tests](../../ci/tests/checks/manifests.rs) exercise both
the website and WebAssembly manifests. The site's
own audit and build run without CI. From the website directory, use
`npm run build`. It calls wasm-pack and runs Kio through Cargo unless
`KIO_BIN` supplies the compiler. Schedule the example and build steps
in the CI caller. Release the compiler slot before browser tests.
Exercise the native job with and without Cargo serialization. Validate
the retained compiler even after a second build replaces the original.
A smoke failure must stop the remaining browser commands.

Exercise the compiler's manual packer without CI scripts in its Git
index. The checkout contains both the source and distribution manifests.
An unpacked source crate can sit in an unrelated repository. Follow the
[manual audit](../skills/audit-bundled-docs/SKILL.md) for both paths.
Exercise the [source crate helper](../../ci/README.md#prepare-the-source-crate)
with an isolated Git fixture and a stand-in for Cargo. Check offline
preparation, refusal of dirty, untracked and linked inputs, and propagation
of the final status. Keep the preparation job on `publish --dry-run`.

Read test inputs as data. Derive expected results from the documented
contract or an independent reference. Changing an implementation and
its expected answer via one shared table can conceal a regression.
Exercise [both sides of the boundary](../skills/audit-local-running-guidance/SKILL.md#ci-dependencies).

The [generator](../../ci/infra/kio-gen-rs/README.md) reads its macro
fixtures when a batch starts. Build the crate in isolation, check that
missing runtime inputs prevent output and compare complete generated
directories for a fixed seed with one and several workers. Use the same
fixture revision and check the separate control and mutation paths.

For the Python runner, regenerate
[the reference list](../../ci/infra/kio-test-runner-rs/src/shared/python-stdlib.txt)
directly from the CPython headers pinned in the
[backend specification](../../specs/backends/python.md). Collect the quoted
module names in each `Python/stdlib_module_names.h`, sort the union in
byte order and write one name per line. Keep the runner tests offline.
Exercise default and explicit names, including platform-specific modules.

## Cache hosted builds

Restore tools and compilations that are expensive to reproduce and likely
to recur. Scope runner artifacts to the platform, architecture, toolchain
and suite. Allow a fallback across source changes only when the runner
validates each artifact against its inputs. Keep random program builds
local to the job. A new seed rarely exercises the same generated package.

Before adding an archive, compare the time to restore and save it with
a cold run. Inspect the repository's cache usage and eviction pressure.
Keep keys independent of run IDs. Exclude private working notes,
scheduling history, credentials, failure logs and test results. A cache
miss must still allow the job to run every requested check.

## Set hosted test timeouts

At [release closeout](../skills/publish-release/SKILL.md#review-hosted-ci-timeouts),
use the completed GitHub Actions jobs from Tests and Checks for that
release. Group by platform and comparable workload. Use each job's start
and finish times, excluding queue time. Include successful jobs even if
another job in the run failed. Use the slowest success across attempts.
A timeout gives a lower bound. Investigate interruptions and regressions.

Add 50% to the measured duration and round up to the next multiple of
15 minutes. For a duration in seconds this is `15 × ceil(seconds / 600)`
minutes. Raise the next release's limit only when the result exceeds
the existing limit. For example, 93 minutes and 21 seconds calls for
150 minutes. Raise 120 to 150 and leave 150 or 180 unchanged.

Keep both Linux coverage axes distinct. The portability jobs vary only
by case coverage. Preserve the limit for an unmeasured workload until
there is comparable evidence. Check scheduled defaults, manual selections
and per-platform overrides after editing the workflow. Reducing coverage
to meet a timeout requires its own decision.

## Check corpus tool preparation

Test a program from a clean checkout without setting tool overrides.
Only selected runner features should build. A library needs no runner.
Share a single build of `kio` and `kio-prime` across corpus, integration
and proof checks. Read the feature list from the distribution manifest,
disable defaults and add only `prime`. Compare the resolved `kio-lang`
features in both Cargo graphs and the artifacts for the library and both
executables. Fail even on a transitive difference. Reject an unexpected
output path or changed compiler inputs during the build.
Keep all-feature Rust tests and check `prime,cli,parallel` without
`surface` separately. Hold the Cargo permit through both copies. Use a private
target directory with the scheduler disabled. Preserve standalone
overrides for controlled comparisons. Check `test preview` without
any tool binaries and confirm that it builds nothing.

For changes to case output, check `--show-output` with passing and failing
fixtures. Verify both streams, status, byte counts and canonical order with
several jobs requested. Showing output must preserve the original verdicts.
For `test update-expected`, require named producers, reject ambiguous
writes and test a multi-case failure before accepting any output. Preserve
diagnostic patterns, ignore markers and the exit categories used for routing.

## Check scheduler portability

Exercise [the scheduler checks](../../ci/README.md#check-the-scheduler)
with the launcher built from this checkout. Both entry points use the same
scheduler library. Its self-test must take all three permits in order,
run a child with known output and remove its isolated state. Preserve the
standalone scheduler's build ID check and the launcher's help check.
Keep the locked scheduler crate tests separate from the self-test.

## Reproduce compiler portability checks

Use `kio-ci test profile show windows-ci` and
`kio-ci test profile show macos-ci` to inspect the two workloads. Keep the check names and scoped caps in the profile registry.
Expand them into ordinary arguments for both display and execution.
Include the scheduler self-test and crate tests, compiler library tests,
smoke package and compile sweep. Verify cancellation and cleanup with the
native process supervisor on Windows. Preview a seeded sample
and an explicit full sweep. A preview does not establish that a platform
can run those checks.

Compare [the individual compiler checks](../../ci/README.md#reproduce-the-compiler-portability-checks)
with the hosted commands. Keep Cargo’s default feature selection for all
three. Use `compiler-library` for library tests and `compiler-tests` for
the full default test selection. The smoke build retains a private copy
of the default `kio` binary. It checks the complete target list without
discovering host tools. Run the smoke package in a new directory so that
an earlier build cannot supply a missing output.

Run `compiler-smoke` and `golden-compile` together without `KIO_BIN`
to exercise a shared default-feature `kio` build. A mixed plan can
also require the shared compiler pair. Keep each case attached to the
build selected by its suite and keep both snapshots until workers drain.

## Validate the CI workspace

Use `ci/target/debug/kio-ci exec cargo test --locked --manifest-path ci/Cargo.toml`
for the CI code and `kio-ci test run hygiene/kio-ci hygiene/kio-ci-scheduler-rs`
for formatting, lint and tests of both the CI workspace and scheduler.
The [native workspace commands](../../ci/README.md#check-a-rust-workspace)
accept separate paths for the launcher and scheduler. Compare working
directories, feature sets, locked flags and test invocations with the
owning manifest. Verify an injected tool failure, including its stderr.
Exercise the runner with a single work slot and serialized Cargo. Only
the tool should hold the compiler permit.

Cargo can replace the launcher's path during its own integration tests.
Keep a private copy for workers when the CI workspace tests are selected.
Use the same copy for retries, compiler proxies and child checks. Check that
a later probe still uses the original executable after a replacement and
that the private copy disappears with the run. When changing build profiles
or development dependencies, check whether Cargo reuses the bootstrap binary
for integration tests.

For compiler tests, hold the Cargo permit across a shared build and both
executable copies. Keep the binaries together through the all-features
suite and compare every generation with the compiler inventory. A failed
source search must fail the check. Verify the packaged archive against
the [canonical manual](docs.md#website-and-offline-bundle-inputs).
Select [compiler integrations](../../ci/README.md#check-the-compilers-integrations)
together and separately. Preview must leave the build untouched. Verify
one shared build even with simultaneous first requests, propagate build
failure to every dependent check and preserve independent verdicts.
Run the Rust determinism check on cold copies at the same path for
each pass. Exclude existing outputs and shared typed caches. Compare
the generated source bytes and preserve the original worktree.
Keep README examples isolated even if they declare the same module.
Check fences nested as text in other languages, missing module headers
and unclosed examples. Run documentation commands from the package root
and distinguish these checks from the kiodoc fixture suite.
Check [Cargo output ownership](cleanup.md) before cleaning either build.

The scheduler's own development profile omits debug information and
skips post-link stripping. Check bootstrap and the scheduler tests with
a core Rust install on macOS. Optional coverage tools can provide an
LLVM library absent from the core install and hide a failing strip step.

### Run individual repository checks

Build the [native executable](#verify-standalone-commands) once.
Use `test list` to find groups. List the native checks under a group
and use their full logical names.

```sh
ci/target/debug/kio-ci test list repo-lint
ci/target/debug/kio-ci test preview repo-lint --exclude=repo-lint/version-check
ci/target/debug/kio-ci test run repo-lint
ci/target/debug/kio-ci test preview repo-lint/golden-bucket-exit repo-lint/skill-frontmatter
ci/target/debug/kio-ci test run repo-lint/golden-bucket-exit repo-lint/skill-frontmatter
```

The `repo-lint` group includes every registered native repository check.
On Unix, Brush drives the [guidance fixtures](../../ci/fixtures/guidance/).
The heading validator exercises installed shell and awk combinations.
The cleanup examples run under a POSIX shell against stand-ins for Git,
deletion and cache commands. Capture every example under the shared
cache heading, including the read-only commands and dry runs.
A group and one of its members select the member once. Use repeatable
`--exclude=PATH` to remove whole checks or groups before discovering tools.
Each omission is reported as `EXCLUDE`. Compare the preview and the run
with identical filters. Keep reduced coverage explicit when reporting.
Use case selection for individual fixtures.

Preview resolves the request without running checks. Run resolves the
Git worktree even from a nested directory. It prints a verdict per check
and the size of each successful inventory. A failed check exits 1.
An invalid selection, including a missing or repeated name, exits 2.
Rerun the same command after fixing the problem. Output goes to the
terminal. Use the [integrated gate](local-ci.md#local-gate-coverage)
for the complete suite.

Run `kio-ci test run repo-lint/version-check repo-lint/license-check` to
check the release version, independent tool pins and dual licensing.
Keep the [shared manifest list](../../ci/src/checks/repo/manifests.rs)
in step with the [versioning audit](../skills/audit-versioning/SKILL.md).
Check the owning package fields, every local entry in each Cargo lockfile,
the name and version in each npm lockfile header and root package, and the presence
of every tracked package outside the fixture exclusions.

Run `kio-ci test run repo-lint/golden-reference-deps` to check tracked
links to the macro library and byte copies of its five reference
modules. A checkout can materialize an indexed link as a file containing
its target. Verify that case as well as ordinary links. Follow the
[corpus audit](../skills/audit-corpus/SKILL.md) for dependency ownership.

Use the [external linters](../../ci/README.md#select-repository-checks)
from the pinned environment. Keep Markdown globs literal, pass each
script path as one argument and bound ShellCheck batches for Windows.
Apply actionlint and zizmor to hand-written workflows. The generated
`release.yml` still goes through ryl and its dedicated release
checks. A workflow finding must not skip the release or contribution policy self-tests.
Exercise the actual workflow scripts with the offline GitHub fixtures in
`ci/infra/contrib-run-selftest.cjs` and `ci/infra/pr-policy-selftest.cjs`.

Run `kio-ci test run repo-lint/backend-api-stability` on a full clone.
Check changes to the history walk against disposable Git histories.
Include two branches that independently promote the same backend.
A branch that demotes only one promotion cannot silently cancel both
at a merge. Check the initial rollout, renames, shallow history and
missing, duplicate or misplaced trailers too.

Run `kio-ci test run repo-lint/handbook-inventory` to check diagnostic
articles and exit links. Keep `kio-rs/handbook_test.rs` buildable with
`rustc --edition=2024 --test`. It reads the typed registries directly.
Test missing and misclassified articles, duplicate links and incorrect
warning references. Check that compile and test failures reach the runner.

For `kio-ci test run repo-lint/blog-lint`, keep the post metadata checks
in sync with the site generator. Exercise an untracked post, individual
curly quotation marks, non-ASCII prose and mixed good and bad links
on the same line. Check both GitHub web and raw links.

For `kio-ci test run repo-lint/dep-materialization`, test a missing tree,
an index-only addition and a committed tree separately. Verify both
`SKIP_DEP_MATERIALIZED` locations. A tracked ignore file still needs
checking for every exempt case. Use
`kio-ci test update-sources --committed-deps` only for an
intentional bulk regeneration and inspect the resulting changes.
Check producer order, paths with spaces and a cycle that fails before
any write. Verify that `update-sources SUITE/CASE` honors the same source
exemptions and marker rules as the gate and preserves expected output.

Run `kio-ci test run repo-lint/emissions-corpus` to validate the whole
emissions corpus before execution. The lint also compares the backend
catalog with `specs/backends/`. For a temporary test corpus,
`KIO_EMISSIONS_CORPUS_ROOT` changes the input root for the cases alone.

Keep documentation checks separate from test selection. Discover
implementations and cases from the tools and corpus. Listing, previewing
and running implementation tests must work when a page moves or a
heading changes. A test of the documentation itself may read the pages,
run their examples and report disagreements with the implementation.
Check all emissions buckets before any host filter.
For [execution](../../ci/README.md#check-generated-host-code), keep
the case tied to its own backend. Validate the whole inventory even
on a focused run. Check a missing client tool and a mismatched explicit
backend. Neither may give a passing result. Exercise both a script and
a sampled-out case with a warning. A JavaScript client uses Node. Keep
the old Node pin confined to its offline compatibility witness.
See the [emissions audit](../skills/audit-corpus/SKILL.md#emissions-generated-host-evidence-contract).

For [Haskell emissions](../../test-data/emissions/README.md#layout) and
the Haskell host guide, test a cold Cabal build without network access.
Use a private configuration after toolchain selection. Even an offline
build can try to initialize a default repository when the config is
absent. Check a fresh store with unrelated `CABAL_CONFIG`,
`GHC_PACKAGE_PATH` and `GHC_ENVIRONMENT` settings. Verify `base` and
`text` in the selected GHC's global package database. Keep package
resolution unchanged for ordinary tool invocations.

After changing a runner protocol, rebuild the launcher and run
`kio-ci test run repo-lint/dyn-load-prime-coverage repo-lint/dyn-load-host-surface`.
The first check uses the same parser and adapter support table as the
interpreter runner. It reads each eligible root package once for both
its build block and its Kio′ target. The second check validates
`DYN_LOAD_HOST` against the loader source, protocol and bridge. Remove
the marker and rename a fixture to check for lost coverage. Resolve
the shared packages from [the POC index](../../test-data/meta/poc.tsv)
in both the launcher and the generator. Exercise the affected runners to check
behavior. See the [corpus audit](../skills/audit-corpus/SKILL.md).

### Follow a run and repeat failures

Use `--jobs=N` for a per-run worker limit. Keep the scheduler's inherited
`KIO_CI_SCHEDULE_JOBS` unchanged. Test two serial runs in the same queue
with two work slots and verify both can hold a slot simultaneously.
A child already holding a work permit can only reuse that permit.

`--scheduler-compiler-jobs=N` sets the active queue limit once. An
unflagged run joins without changing it. Keep the setting independent of
the environment inherited by child processes. Test changes from another
worktree, waiting requests, completion, crashes and quiet intervals.
Verify `kio-ci scheduler status`, `scheduler set --compiler-jobs=N` and
`auto` against the same queue used for admission. Keep both job flags in
focused retries. Changing concurrency must preserve coverage.

Test compiler admission with a single slot and a child that requests it
again. The child must finish while its parent holds the slot.

When changing [adaptive admission](../../ci/infra/kio-ci-scheduler-rs/README.md),
test nested limits with separate usage at every level. Simulate both
quiet and busy siblings and a missing counter. Distinguish signals used
to slow admissions from evidence that a particular worker ran out of
memory.

When tuning memory use, measure the affected phase on identical inputs.
Preserve assertions, coverage and caller settings. Keep optimization
levels fixed except for the [compiler hygiene tests](../../ci/README.md#scheduling-history),
which have two approved profiles. Choose between them once from the
memory policy and total capacity. Use transient pressure only to limit parallelism
within this build. Report the selected mode and any fallback. Distinguish
compiler options in cache keys and timing records. Exercise both
direct and cache-backed runs, including a return to the original mode.
See the [Java measurements](../../evidence/ci-performance.md#java-compiler-memory).

For [automatic retries](../../ci/README.md#when-a-compiler-cannot-start),
keep the original job, tools and first failure. Only defer an independent
frontend check if the OS refused its only launch for lack of memory.
Drain the parallel workers and release their permits before retrying.
The serial attempt must complete before claiming recovery. Exclude both
attempts from timing history. Keep a signal or an ambiguous failure visible
and check the cause before repeating other work.

For a run that may outlive the terminal, use `--keep-logs` and save
the [printed location](../../ci/README.md#keep-run-logs). For a remote
worker record the machine too. Check the PID and the last starts and
results in `run.log` before restarting anything. Read `exit` for the
final status. A missing status can mean a live task, interruption or
storage failure. Log retention is independent of `--no-history` and
`--no-live`. The numbered files are verdicts and diagnostics, not a
transcript of every child process.

Check the printed seed before comparing draws. The selection precedes
compiler and runner preparation. Keep this phase visible on slow starts
and separate from the per-check timings. During execution,
`kio-ci test run` reports elapsed time, finished, active and queued
checks and the longest active check. Active includes workers waiting
for permits. Follow the [output modes](../../ci/README.md#follow-a-run).
Check the compact live display and the separate streams. Use `--detailed`
for an append-only transcript or `--no-live` to defer results until the
final report. All modes group failed checks with the same
arguments. When every check fails, repeat the original command with
any generated seed included.

Run the printed commands with the same checkout, compiler and runner.
They use POSIX shell quoting, including in Git Bash. Repeating a named
case needs no sample seed. A focused JavaScript retry keeps its edition
and executes the host again. A compile-only failure stays compile-only.
To investigate contention, keep the original arguments and seeds too.

When changing the inventory, compare discovery, selection and results
by identity. Run `ci/target/debug/kio-ci exec cargo test --locked --manifest-path ci/Cargo.toml --test checks`.
Use deliberate failures to verify the same input boundary in the native
and shell checks. Compare warm runs with the same check and file lists.

### Verify optional reports

When a report stops answering its question, check both the `kio-ci`
implementation and the audit procedure. Update the affected selection,
budget checks, diagnostics, help, skill and examples together. Replay
the case that exposed the gap and a valid control. For cost drift,
test the plan with recorded timings before spending another campaign
budget. Preserve raw outcomes and distinguish an inconclusive sample
from a successful measurement. Keep host-specific timings in local
evidence.

For coverage reports, check that progress remains visible in the
[logs](../../ci/README.md#check-the-optional-reports) while cases run.
Verify that both readers still require every selected result when
progress lines mention the same checks.

Use the [reporting audit](../skills/audit-reports/SKILL.md) to choose a
budget and interpret results. After building the [native executable](#verify-standalone-commands),
inspect the available reports and exercise their harnesses.

```sh
ci/target/debug/kio-ci report list
ci/target/debug/kio-ci report run fuzz --help
ci/target/debug/kio-ci report run mutation --scope-self-test
ci/target/debug/kio-ci test run smoke-reports
```

Exercise the [optional helpers](../../ci/README.md#check-the-optional-reports)
with another plugin of the same name in `CARGO_HOME/bin`. Verify the actual
executable and its Cargo command. Preserve Cargo configuration, compiler
wrappers and scheduler admission. In a clean setup check that only an explicit
coverage installation adds Rust's LLVM tools. With a missing component or
executable, verification and reporting must fail without trying to install it.

A single report receives its arguments unchanged and returns its own
status. Keep relative evidence paths relative to the caller. A finding
can be a successful analysis. The mutation campaign validator also
reports unfinished triage through status 3. Check the report's evidence
before treating an exit as a verdict.

For the generator coverage report, exercise
`kio-ci test run repo-lint/kio-gen-coverage-isolation-selftest`.
Keep a zero-program control and a treatment that reaches additional
lines. Fail an incomplete batch or a batch with only rejections before
running the authored suite. Check the compiler identity, isolation of
LLVM profiles and the exact source and line totals across both exports.
Supply the shared build’s uninstrumented `kio-prime` to each workload.
Exercise both script lookup and recompilation of the emitted package.
When changing instrumentation, use a small isolated compiler fixture
with real LLVM tools to verify that the added lines are measured.

When changing the evaluator mutation campaign, run
`kio-ci test run repo-lint/mutation-shard-selftest`. Check the clean
revision before listing candidates and after each shard. Compare the
actual selections with their positions in both inventories. A failure
during restoration must leave the shard incomplete. Use an isolated
small Rust fixture to exercise mutation and restoration without
launching the compiler campaign.

For the fuzz report, test the status and evidence rules with
`ci/target/debug/kio-ci exec cargo test --locked --manifest-path ci/Cargo.toml --lib reports::fuzz::tests`.
Keep the target build separate from the per-target budget. Verify a fresh
artifact in the current invocation's directory before accepting a finding.
Retain nonempty evidence directories even on failure.

Reserve `kio-ci report run all` for an explicit request for all four reports
when the default budgets are appropriate. The ordinary optional audit
omits mutation campaigns. It tries each in sequence and returns 1 if any failed.
Pass custom options to one named report at a time. Keep analysis costs
out of ordinary tests. Exercise the underlying tools through the smoke
checks and note which optional tools were present.

### Check the Linux editor jobs

For changes to server discovery, run
`kio-ci test run repo-lint/devcontainer-code-cli-selftest` on Unix.
Include a working `code` forwarder that exits successfully without
installing anything. Check which server received the install request.

Use `kio-ci test run vscode-e2e devcontainer-lifecycle` on a supported
Linux host for the editor and attach checks. Require the three editor
launches and the staged server's installed extension list. A successful
hook can still have skipped installation. Keep concurrent npm builds
in separate trees. The [cache guidance](../skills/free-disk-space/SKILL.md#caches-and-generated-output)
covers the server archive.

Verify `ci/target/debug/kio-ci toolchain verify --core` in the
checkout before the attach test. If the provisioner changed after
the image build, install that selection in the container. Test with
`KIO_CI_SCHEDULER_BIN` unset. The lifecycle check supplies its running
executable as `KIO_DEVCONTAINER_CI` so the hook can call `exec cargo`
under the existing work permit. A standalone attach uses
`ci/bootstrap.sh` to obtain the launcher.

### Changing corpus discovery

Use the existing layout and execution mode wherever they suffice. Follow
[the marker and index rule](../../test-data/README.md#how-focused-checks-choose-examples).
Keep a property that any case can independently satisfy with that case.
Put a deliberate choice of examples in `test-data/meta/`. Test that a
copy of a case inherits its properties without joining a fixed selection.

Keep [how the launcher reads the corpus](../../test-data/README.md#how-kio-ci-finds-and-runs-cases)
current when changing discovery, case selection or the meaning of any file.
For each marker or index, document its location, valid contents, effect,
default when absent and interaction with other files. Update the relevant
suite guide and [corpus audit](../skills/audit-corpus/SKILL.md) with it.
Verify the documented selection against both a preview and a focused run.
Test a missing or stale entry and a conflict that could silently drop work.

### Adding or changing a case execution mode

Use exactly one regular `run.*` file unless the golden is a standalone
`COMPARE_KIO_PRIME` comparison. Only `run.args` may accompany this marker.
Follow [case authoring](kio-authoring.md) and keep the purpose of a case in
[`case.txt`](../../test-data/README.md#where-case-commentary-goes). Keep
execution metadata in the script. Read the whole script through Brush on
the native script paths. Never infer operations by matching shell text,
even when an apparent prefix would be cheaper to run directly.

When a common workflow warrants a new marker, define its allowed suites,
contents, working directory, compiler and host requirements, sampling and
expected results. Change discovery, validation, preview, execution,
generators, authoring instructions and audits together. Exercise the new
mode, missing and misspelled names, invalid contents and all conflicting
pairs. Test a failing command after a successful one. Preserve the old
assertions and case explanations when migrating fixtures.

### Check documentation cases

Run `kio-ci test run kiodoc` for the full fixture set or give a listed
name. An empty `run.doc-check` invokes `kio doc check` in the case root.
Brush runs every command in `run.sh` for the other cases. Compare exit
status, output and diagnostics and retain dependency checks for any workdir.
Use `kio-ci test run docs/package` separately for the documentation tree.

### Check a named frontend verdict

Use a `run.check-only` case to test acceptance or rejection without
choosing a backend. Build Kio and the CI executable as below. For example,
from the repository root on a Unix host, run

```sh
ci/target/debug/kio-ci test list goldens
ci/target/debug/kio-ci test preview goldens/11_parse_error/braced_unit_value
KIO_BIN="$PWD/kio-rs/target/debug/kio" ci/target/debug/kio-ci test run goldens/11_parse_error/braced_unit_value
```

The command runs `kio check` once in the fixture's workdir. It compares
the exit status, stdout and the selected stderr policy. It matches
literal diagnostics in memory and uses `git grep -E --no-index` for
extended regular expressions. Each pattern must match a line. Errors
in patterns fail the check. Any temporary copy of stderr belongs to the
invocation's private work directory.

Keep both compiler commands available to host scripts through the same
resource and diagnostic proxies. With a custom `KIO_BIN`, use its sibling
`kio-prime` or supply an explicit `KIO_PRIME_BIN`. Exercise the pair in
isolation and alongside a castle. Check both script lookup forms. A
missing companion must leave ordinary scripts usable and block accidental
selection from `PATH`. Direct Kio′ checks reuse their selected frontend to
compile the emitted package on a `--compare-kio-prime` rerun.

A script with the `# ROUTING: case-binary` header can also supply
the frontend verdict. Only use it when the whole script is independent
of the target. Brush executes every command and the runner compares
the script's status and output, including diagnostics from setup steps.
Keep [child process details](../../ci/README.md#inspect-a-failed-script)
outside the compared streams. Report only the program name and status,
since arguments and environment variables may contain private values.

Check the [regular golden suite](../../ci/README.md#run-regular-goldens)
with a case seed and a named pool. Count `[lint]` results independently
of selected programs and hosts. Host exclusions must retain lint. Check
the printed retries both for a lint failure alone (`--lint-only`) and
for a program failure with lint enabled (`--also-lint`). A named run
must preserve required comparisons. Check that the retry requests any
additional comparison selected by the suite. Check the
[Kio′ frontend selection](../../TESTING.md#checking-the-kio-frontend)
against the tracked markers and exemptions, including cases at the top
level. Verify a focused rerun with `KIO_BIN` set to a failing program.
For the [dynamic loader](../../TESTING.md#checking-the-dynamic-loader),
check both a cold build and a cache hit. Exercise a missing or conflicting
marker and a failed guest. Keep the driver cache argument in
[PROOFS.md](../../PROOFS.md) aligned with the assembled inputs and publication
rules. For [combined selection](../../TESTING.md#combining-golden-checks),
compare a seeded preview with and without an explicit host list. Adding
a verifier must retain exactly the same ordinary cases. Count each
verifier's source checks separately from its selected programs. Check
that scoped caps override the parent cap in either order and that an
inactive verifier cannot silently accept a coverage option.

For a golden with `WARM_REBUILD_STABLE`, also check the
[cold and warm comparison](../../ci/README.md#check-runner-cache-behavior).
Use one private copy for both calls, with the run's shared typed cache
disabled. Confirm both runs agree on the full diagnostic even if the
ordinary expected pattern matches both outputs. Retain the independent
case verdict. Prime inputs skip the comparison.

### Inspect shared runner artifacts

Run `kio-ci cache info` and [check the selected root](../../ci/README.md#inspect-shared-runner-caches)
before discussing cleanup. For a custom suite root pass the same
`--cache-base=DIR` to the inspector. Compare sizes with the actual
regular files. For a hit across runs, select the same test, backend and
toolchain twice. When naming multiple backends pass `--all-impls` so both
runs cover each one. Check compiler calls, then change the input and
verify a miss. Preserve isolation for cold-build checks.
If the kind, schema, key, namespace or filename changes,
update the inspector and verify the published layout with
`kio-ci test run runner-cache-hermeticity`. A staging file, metadata
alone or an empty output must fail the cold build check.

Keep artifact recognition in the shared runner cache schema. Return the
guarded artifact to the caller and keep it alive until the last command
using the path finishes. Borrow it when building a command. A command
copies its arguments and cannot hold the lock on the caller's behalf.
Check both a cold result and a warm hit during concurrent eviction.
Use the same eviction code for automatic pruning, manual collection,
clearing and previews. Exercise a second toolchain partition when
changing budget handling. Check that `cache clear runners` covers the
same partitions as inspection across suites, leaves dependency downloads
intact and skips active readers. A bad selector must never broaden cleanup.
Keep [Caches and generated output](../skills/free-disk-space/SKILL.md#shared-test-runner-artifact-cache)
and the CLI examples in sync.

### Run a named host golden

Check the printed host pool and versions against `kio-ci toolchain list`.
The [host example](../../ci/README.md#run-a-host-example) uses JS and Python.
Run `kio test` once for `run.test-only`, independently of host selection.
Compare the report with `expected.stdout` and require a passing law.
For `COMPARE_KIO_PRIME`, require a successful build and identical output
trees even for a named run. An additional `run.args` requires program
execution too. Check that `--compare-kio-prime` neither duplicates a
required comparison nor needs a runner when there is no program. Verify
the suite’s additional [compiler inputs](../../test-data/meta/goldens.toml)
against the named law tests and preserve their generation coverage.

For a `run.args` rejection, check the command that owns the expected
exit. Surface packages reach frontend errors and failed laws during
`kio test`. For Prime or a build error, use the actual target build.
Keep the written selectors. A failed dependency fetch or output probe
cannot stand in for the rejection. Cases in `90_runtime_exit` require
a successful build and the expected status from the host runner.

For a `run.args` program the launcher builds the selected runners.
Leave `KIO_RUNNER` unset for a multi-host run. For a single host, use
`--impls=python --impl-version=both` to try both verified interpreters
or `--impls=python@3.10.22` for an exact local version.

Discovery is the default. An explicit `--impls` list and `--pinned-impls`
require the selected tools even if sampling would miss a backend. The
default `--sample-impls` draws one applicable host per case. Use
`--all-impls` for every applicable host in the selected pool. Compare
`test preview` and `test run` with the same `--impl-seed=N`. Record the
pool and tools as well as the seed. Dependency setup and package tests
run once per case. Each host gets a separate build and verdict.

Inspect the output plan against the generation baseline. Named host
checks support one package with a target of the same name as the backend
under `out/HOST/`. After dependency setup, the runner copies the inputs
into a fresh directory, excluding `out/`. Links must stay in `test-data/`.
Each selected external compiler or interpreter uses its own environment
and runner cache. Both versions run against the same build, each with
fresh standard input and its own output comparison. Use the integrated gate for
the complete suite and other standard package layouts.

A golden with a host-specific `run.sh` owns its command sequence. Check
the script with `kio-ci test run goldens/00_success/dep_fetch_git_dependency --impls=js`
and repeat with a second applicable host. Each tool version gets a fresh
copy. Verify the runner receives the package name only when unambiguous
and absent from its arguments. Test a failing command, an undispatched
equivalence law and a warning failure. Keep the compile-only sweep's
host-script exclusions distinct from the full host run.

Use `runner-cache-hermeticity` to check compiler cache redirection.
Resolve the available cache-backed hosts from the catalog. Keep tool
discovery and Cargo builds outside the probe. Redirect only the runner
and its children, preserve the home directory and mise cache, and
disable the runner's compiler wrapper for this cold compilation.
Require a published artifact even if the environment disables caching.

For the [cache check](../../ci/README.md#check-runner-cache-behavior),
keep the cache kind in the host catalog aligned with the runner adapter.
Exercise both marked goldens on Rust, Go, Java, Haskell and Swift. Check
that the ordinary run keeps its cache settings and only the additional
pair forces caching on. Each pair gets fresh inputs and its own cache
per version, with the same toolchain, arguments and input on both runs.
Publication and identical results alone cannot show that the second
invocation avoided compilation. Use the runner's compiler observer for
that question. Check [cleanup](cleanup.md) after success and failure.

### Run a named JavaScript golden

Use a `run.args` success case for an actual host verdict. Preview first,
then let the launcher build both tools from the revision under test.

```sh
ci/target/debug/kio-ci test list goldens/00_success
ci/target/debug/kio-ci test preview goldens/00_success/exec_hello_world --impls=js
ci/target/debug/kio-ci test run goldens/00_success/exec_hello_world --impls=js
```

Inspect the printed compiler and runner paths. The runner uses embedded
QuickJS. The explicit spelling `--impls=js@es2020` selects the language
edition. It does not select a Node version. Check the package name,
namespace and protocol in preview. Start each custom `run.sh` in a fresh copy of the entire
case. Keep its temporary directory separate and set `TMPDIR`, `TEMP` and
`TMP` for the script and child tools. Use `KIO_TEST_ROOT` to locate
shared read-only inputs. Leave cleanup to the runner after child processes
finish. A case must not install cleanup traps or assume it runs in the checkout.

For scripted language-server clients and native documentation or emission
checks, use the [case tools](../../ci/src/proxy/fixture.rs) through
`"$KIO_CASE_TOOL"`. Keep the scenario explicit in the script. Pass paths
and expectations as arguments. Preserve the boundary between golden and
emission cases. Exercise a failing input for each new kind of observation.
When inspecting one function, check that a neighbouring function cannot
supply the evidence if the subject is absent.

For loader scripts, pass the path of the generated Kio′ package to
`"$KIO_ENCODE_PRIME"`. The runner supplies this private executable
alongside `KIO_BIN`. Keep shared Kio fixture sources under `test-data/`.
Verify byte-for-byte encoding of the guest, including the manifest,
nested modules, control characters and input assembled by the script.
Run `kio test` in the staged loader package before building it. If the
guest also declares laws, test both packages. Check that skipping either
invocation fails the case.

The harness sends `input.stdin` when
present and compares the program output and diagnostics. Pass the open
fixture to the scheduler's capture method on every attempt. By default,
captured commands read EOF on every platform. A failed build
must prevent execution. Request host and compile sweeps separately to
avoid simultaneous builds of the same output. Use the corpus harness
for additional checks wired into the complete suite.

### Run a named TypeScript golden

Use a TypeScript `run.args` success case.
Try the [example](../../ci/README.md#check-a-typescript-example).
Use `--impls=ts@VERSION` for a specific installed checker, or
`--impls=ts --impl-version=sample --impl-seed=42` to repeat a draw from
the verified versions. Check the printed checker versions, generation
baseline and JavaScript edition separately.

For a single `ts` target in `out/ts`, the runner stages fresh inputs
after dependency setup, verifies the compiler's output plan and requires
both the declaration and JavaScript from that build. Each selected
checker runs with `--strict --noEmit` before QuickJS runs once. Fixture
links must resolve within `test-data/`. For other layouts or additional
host checks use the integrated suite.

For [Python declarations](../../ci/README.md#check-python-declarations),
use the selected environment's Node and Pyright. Check the language
floor for the emitted generation even on newer interpreters. Require
the generated runtime, stub entry point and re-exported shards. Pass
all of the stubs to Pyright. Use each selected environment and compare
the reported versions with the preview. For both Python and TypeScript,
check declarations from comparison cases even without a host program.
Run `kio-ci test run python-stub-selftest` when changing the Python
checker versions or stub layout. Preserve the positive and negative
clients, the full first shard, the wide member checks and the runtime
import check.

### Exercise castle programs

Use `kio-ci test run castle-contract-selftest` when changing the castle
inventory or the stdin rule. It exercises discovery and validation
without building a compiler. A declaration in a dependency alone
requires no input. The same declaration in the consumer must fail
until an input fixture is present.

Run `kio-ci test preview contrib --all-cases --pinned-impls --all-impls`
to see the contribution programs, libraries and source checks. Verify
the file allowlist before filtering, including invalid entries outside
the requested case. Test omitted programs, empty directories, stale
markers and the upper tool versions separately. Only exercise reviewed
fixtures. Follow the [contribution workflow](contributing.md) for PRs.
A PR run uses the exact `contrib/NAME` selector on every applicable
backend. Make sure no other script runs, even when another case carries
`KNOWN_FAILING`. Check that a sampled suite retains reproducers, warns
on a completed mismatch and fails if the case now passes. A missing tool
or invalid output matcher must still fail the run.

For proof-of-concept packages, [run `poc`](../../ci/README.md#check-proof-of-concept-packages)
or select `poc/NAME`. The default includes every program. Use
`--case-coverage=poc:sample` for up to ten, or give a count. Keep
the `[lint]` result for every package in the group even when its script
falls outside the sample. Check the root library through Kio′ independently
of the script. For TypeScript and Python, verify every package’s declarations
in its own output directory. Include a nested demo in regression tests.

List `castles` and select a `castles/NAME` or the whole group. See
[the castle example](../../ci/README.md#select-castle-programs).
The group samples ten programs by default. For lists, previews and runs,
check every direct child, including a directory missing `expected.exit`.
Require the README files, success status, `run.args` and output assertions.
Check for `input.stdin` when the castle's own sources use `read_ascii_line`.
Ignore generated output and materialized dependency directories for that
check.

Compare `kio-ci test preview --profile=macos-ci --case-seed=review`
with the expansion from `kio-ci test profile show macos-ci` using
the same seed. Check that `--case-coverage=golden-compile:all` leaves
the castle cap at five. A named host pool, the number of hosts drawn
and the version policy override their own defaults independently.
An exact-only pool needs no inferred version policy.

To exercise the macOS job's four backend choices alongside a separate
compile sample, preview

```sh
ci/target/debug/kio-ci test preview castles golden-compile --case-coverage=castles:5 --case-coverage=golden-compile:100 --case-seed=review --impls=js,ts,rust,swift --impl-version=upper --all-impls
```

Compare case names, exclusions and actual target assignments.
The two groups share a case seed. Each applies its own limit before
checking applicability. The backend flags affect the castles. The
compile sweep still targets JavaScript. Choose `--all-cases` for all
programs or `--case-coverage=castles:all` for only that group.
A case cap limits program runs. Each castle in the group also gets one
source result, including castles outside the draw. Use the source path
from a failure to check that case without a host. For example, run
`kio-ci test run castles/edit_distance_audit --lint-only` with `KIO_BIN` set.

Check the original package once across all selected backends. Refresh
its dependencies before checking formatting, then regenerate declared
trees in dependency order and compare them with Git. A failed initial
fetch prevents dependent builds. A failed assertion fails the run even
when all programs pass. Check the working tree for changes to regenerated
files. Check `IS_KIO_PRIME` with the independent parser in
`ci/infra/kio-prime-check-rs`. Require at least one regular module and
acceptance of every selected module. Include tracked remapped dependencies.
Exclude saved originals, package metadata and the top-level output tree.
In drafts with no tracked files, check all candidate modules.
Exercise both acceptance and rejection after a syntax change. Compare
local binding restrictions with both compilers, including the scope of a
parameter group and the positions where discards are allowed.

For the selected castle programs, check the reported `kio-prime`
path or set `KIO_PRIME_BIN` to the matching executable. In a private stage, the full compiler builds the direct target
and Kio′ together without caching. Check every emitted regular module
with the independent grammar before compiling the Kio′ package. Compare
relative paths, file kinds and bytes, including empty directories.
Any failure of this comparison fails the selected program. Keep the
integrated checks for other output layouts.

Use `ci/src/diagnostics.rs` to verify reports from direct invocations and
script proxies. Keep native path units intact through comparison, even for
distinct names with the same lossy display. Give each compiler invocation a separate report, including the shared test.
Check source and operational warnings on authored inputs. Require an
operational report from a successful Kio′ build and keep it separate
from evidence for the original package. After the last selected host
finishes, check the whole inventory once, including any authored roots
missing from those reports. For a source-only case run that inventory
without requiring operations or packages created by unselected scripts.
Keep fallback compilations under compiler admission.
Exercise both an unexpected warning and a missing report.

For custom scripts, test the compiler executable through a child process.
Run `ci/target/debug/kio-ci exec cargo test --locked --manifest-path ci/Cargo.toml --test exec proxy::`.
Keep both compiler paths absolute and resolve them before changing the
script's search path. Check build drivers as well as the compilers they
start. A driver can compile in process. For a compiler called through a
library, check the [scripted invocation](../../test-data/README.md)
with one compiler permit. The enclosing process and its children share it.

A script can handle a compiler failure and then exit successfully. The
final inventory must still reject a failed warning check.
For a case with laws, require a `kio test` at the expected status in the
original work directory or a copy containing an identical law. Review the
test selectors separately to confirm they reach every relevant law.

Resolve host commands on the selected toolchain path before prepending
the private launchers. Check that a nested Cargo invocation can pass its
permit to rustc with only one compiler slot. Keep package selection in
the runner separate from compiler admission. Supply the exact package
from the case inventory only when the script supplies no package name.

### Compile a named success case

List the JavaScript compile checks, then preview a case before executing it.
Build the [native executable](#verify-standalone-commands) and use the
compiler from the revision under review. On Windows use the .exe paths.

```sh
ci/target/debug/kio-ci test list golden-compile
ci/target/debug/kio-ci test preview golden-compile/exec_hello_world
ci/target/debug/kio-ci exec cargo build --locked --manifest-path kio-rs/Cargo.toml --bin kio
KIO_BIN="$PWD/kio-rs/target/debug/kio" ci/target/debug/kio-ci test run golden-compile/exec_hello_world
```

Select a single name or the `golden-compile` group. For the group, draw
100 names from the success bucket by default, then check which can run.
Both preview and run report the effective seed, counts and reasons for
exclusions. A draw of 100 can result in fewer than 100 checks. Replay
it on the same source by passing the seed to both commands.

```sh
ci/target/debug/kio-ci test preview golden-compile --case-seed=review
KIO_BIN="$PWD/kio-rs/target/debug/kio" ci/target/debug/kio-ci test run golden-compile --case-seed=review
ci/target/debug/kio-ci test preview golden-compile --case-coverage=golden-compile:all
```

Choose one global policy with `--all-cases`, `--sample-cases` or
`--sample-cases=N` for a positive per-bucket cap. An explicit
`--case-coverage=golden-compile:POLICY` takes priority in either order.
Use `all`, `sample` or a positive number. An exhaustive sweep ignores the
seed. Keep case options off requests for individual names.

A build checks emission without calling the host. Surface
cases run the package tests first. A check-only case uses the frontend
and compares its expected output. For a frontend script marked
`# ROUTING: case-binary`, preview checks shell syntax and the run executes
the whole script. Apply the [same diagnostic rules](#check-a-named-frontend-verdict)
to scripted and declarative cases.
A named case with no applicable target fails planning. Keep ordinary golden runs for
host behavior, source invariants and the full warning inventory.

In a parallel run, [case hints](../../test-data/README.md) identify
long jobs and high memory use independently. Use
[update-ci-scheduling-hints](../skills/update-ci-scheduling-hints/SKILL.md)
when measurements reveal recurring exceptions or earlier advice may
have gone stale. Keep selection, host draws, preview and final report
order unchanged. Run with
`--jobs=1` to execute in canonical order.

Each active case holds one work slot. Its compiler calls also acquire
compiler permits. A dependency fetch needs only work capacity.
Compare serial and parallel results by name. Check that a failed package
test prevents the corresponding build and leaves unrelated cases runnable.

The runner prints the compiler and the private work directory. It keeps
package caches and removes the per-run typed cache after workers finish.
A compiler script or documentation case with an isolated typed cache
releases it when the case ends. With `--keep-failed`, preserve its copy,
temporary files and typed cache together on a failed verdict. A mismatched
diagnostic counts as failure even if the process returned the expected status.
When adding a consumer, check who reads
the files last, including diagnostic comparisons, retries and other
hosts. Keep the owner alive through that read. Test both exit paths
before moving cleanup earlier.
After an interruption, follow [run cleanup](../skills/free-disk-space/SKILL.md#worktrees-and-run-output).
Rerun the failed names with the same compiler and inputs.

### Scheduling history

After selection, `kio-ci test run` reads a snapshot of
[completed runs](scratchpad.md#ci-machines) in this checkout. A
`golden-compile` sweep counts as broad. Named jobs count as focused.
Use `--no-history` to bypass history reads, writes and pruning.
Explicit `--scheduler-stats` still measures the current run and can
write named job measurements to the requested logs. Keep it on hosted jobs, controlled timings and their retries.
Preview, listing and standalone tools leave these records alone.

An exhaustive run can record a service time and resource measurements
for every check. When changing the record format or expanding the
matrix, check that a broad run fits the [history file limit](../../ci/src/checks/history.rs).
A successful exit alone cannot confirm that the next run can read its
measurements.

Hosted runs also request [scheduler statistics](../../ci/README.md#scheduler-statistics).
Keep this summary independent of persistent history. Verify the first
pass and any retries contribute to the same totals. Count direct
compiler waits within total permit waits. Distinguish time occupying
a worker from CPU utilization. When comparing runs, account for setup,
cache state, runner resources, selection, failures and missing samples.

Within each parallel priority tier, estimate each job from the lower
median of matching successful observations. Prioritize jobs that exceed
one worker's share of the estimated work or twice the average of the
known durations in that tier. Start the longest first. Among jobs
that fit, preserve the original order for ties and all
remaining jobs, including those without observations. Matching uses the
platform, worker limits, compiler and runner metadata, job name and
planned steps including tool versions. Rebuilding a tool can leave
a job without a match. The order remains advisory even when cache
warmth or the contents of a case change.

The [live estimate](../../ci/README.md#time-remaining) uses the time a
worker spends on a job, including waits during the job. Take this from
the same measurement as the worker totals. When checks share setup,
keep a worker time for each successful first attempt, even if a worker
ran no commands itself. Give dispatch credit for setup only to the job
that ran it. Each run contributes at most one sample per key to each
measure. Require three or more worker times per job and at least as many
completions as workers. Compare the remaining work per worker with
the longest remaining job. Use completed work per elapsed second since dispatch
to widen the range for a slow queue. With only active jobs left, use
the longest remaining span. Omit uncertain ranges after an overrun,
failure or retry. Never use estimates to decide coverage or admission.

When evaluating estimates, compare the first and last predicted finish
windows with elapsed time from dispatch. Check how many observations
were possible. Treat unavailable readings as unknown and keep guest
measurements separate from host observations. Use the
[local summary](../../ci/README.md#time-remaining) for diagnosis only.
Keep its cadence independent of terminal rendering. Confirm that older
records remain readable and that cleanup skips unrecognized formats.

For golden cases time each admitted command and each embedded script
once. Exclude direct waits for work, compiler permits and another
worker's setup. A script includes any waits inside its children.
Track every direct child in a pipeline until it exits. A missing
timing is unknown, even when a check passes.
Measure repository checks inside their check functions. Exclude failed
jobs and incomplete runs. A history error cannot change a verdict.
Use each job's own sampled peak to plan overlap within its priority
tier. Compare the sum of planned peaks with the run budget and compare
the next job separately with live headroom. Adding live usage to the
sum would charge running work twice. Retain the highest matching peak
across recent runs. Count direct permit waits separately. Never infer
memory from elapsed time, machine load or missing samples. Under
pressure or with no room for overlap, defer even unmeasured jobs.
Test a cold run, recovery and loss of the sensor. A single large job
must still progress. The shared queue controls actual compiler
admission. Measurements never authorize source validation or artifact reuse.

For operations with recurring memory pressure, compare the same work
on several machines and backends before choosing a cold estimate.
A garbage-collected runtime can expand its heap when memory is plentiful.
Check cache hits, pressure and isolated completions on smaller machines
before treating a large peak as evidence of demand. Keep local observations
on that machine. For [loader builds](../../evidence/ci-performance.md#dynamic-loader-memory),
use the host marker and POC index. A larger peak raises the reservation
immediately. Require two measured runs before lowering the estimate.

On macOS compare resident memory with the process footprint, which
also accounts for compressed pages. On Linux include reported swap.
Discard a reading when a child changes parent or the process tree
cannot be inspected completely. On unsupported platforms keep memory
unknown. Keep scheduling records out of case directories.

### Verify standalone commands

[Shared scheduling](local-tools.md#scheduler-native-cargo-serialization)
is recommended when agents run standalone tools. Keep standalone builds
independent of CI. Schedule their work from the CI caller.

Build the launcher at the repository root. Check the
[shared scheduling rules](local-tools.md#scheduler-native-cargo-serialization)
before testing contention.

```sh
cargo build --locked --manifest-path ci/Cargo.toml --bin kio-ci
ci/target/debug/kio-ci exec cargo --version
ci/target/debug/kio-ci exec wasm-pack --version
ci/target/debug/kio-ci exec cargo test --locked --manifest-path ci/Cargo.toml --test exec
```

Use `kio-ci exec -- PROGRAM [arguments...]` to schedule a whole build.
For example, from `website/`, run `../ci/target/debug/kio-ci exec -- npm run build`
(use `npm.cmd` on Windows). The launcher passes arguments directly to the
program in the caller's directory. It holds one compiler slot until the
program exits and honors `KIO_CI_SERIALIZE_CARGO=1`. Keep the build's own
commands independent of the launcher.

Check both direct Cargo forms with the shared capacity policy. A retained
build must exclude a standalone Cargo build on a small machine. Test
`--toolchain=rust -- cargo` as well as `exec cargo`. Confirm a pending
Cargo claim consumes no compiler permit. Keep scripts and arbitrary
programs independent of Cargo detection.

The `wasm-pack` entry takes compiler capacity and honors explicit
Cargo serialization. On Apple Silicon it selects the native
Clang directory and fills in a missing macOS SDK path before launching
the translated tool. Check the selected SDK and compare the exit status
and argument boundaries in the [execution tests](../../ci/tests/exec.rs).

Run the binary directly for contention tests. Launching it through
Cargo can give it the outer build's lease. Use two worktrees and
`KIO_CI_SCHEDULE_COMPILER_JOBS=1`. Check that both commands resolve
the same [queue](../../ci/README.md#scheduling-history) in the primary
checkout, wait in both orders and release capacity
after cancellation. Test paths with spaces, child failures and invalid
wrapper paths. A failed readiness probe must prevent the build. Check
the scheduler's standalone lockfile against its entries in `ci/Cargo.lock`.
Keep CI state and diagnostics out of Git metadata. Follow the
[machine directory rules](scratchpad.md#ci-machines) for shared state,
run logs and optional traces. Verify the actual destination with tracing
enabled and disabled. Keep [cache cleanup](cleanup.md) separate from
queue coordination.

For [release comparisons](../../ci/README.md#verify-an-unpacked-release-binary),
test the receipt written under the compiler build permit. The release
workflow uses a native archive from the same run. Check both the verifier
and its caller through the
[release comparison audit](../skills/audit-local-running-guidance/SKILL.md#release-binary-comparison).

### Baseline coverage

Declare compatibility in the [Rust catalog](../../ci/src/toolchain/catalog.rs).
Give each host's concrete baselines in compiler order. Keep the ordinary
runner, checker and independent runtime requirements distinct. Share the
JavaScript edition between JS and TS. Keep exact pins with provisioning.
Provisioning and host selection read the same [catalog](../../ci/src/toolchain/catalog.rs).
Check [endpoint validity](../../ci/tests/catalog.rs) and the compiler
inventory independently. A matching tool list alone cannot prove that
CI covers every generation the compiler emits.

Compiler hygiene checks the whole catalog against the compiler snapshot
even when sampling or missing a host tool. Reproduce the comparison from
the repository root. Set `KIO_BIN` to the absolute path of a freshly built
compiler from the same checkout.

```sh
ci/target/debug/kio-ci exec cargo run --locked --manifest-path ci/Cargo.toml --example check_baselines -- "$KIO_BIN"
```

A missing or stale row, changed order or incorrect JS edition fails the
check. Reconcile differences against the compiler and backend contract.
Also test the actual tools, including missing and incompatible ones.
Compare the selected compiler and generation baseline against the recorded
test inputs. A release line such as 6.4 can allow several patch versions.
An exact compiler request must distinguish those patches.

Test pool resolution and seeded draws with
`ci/target/debug/kio-ci exec cargo test --locked --manifest-path ci/Cargo.toml --test resolution`.
The test uses a controlled tool inventory. Check that a missing required
pin fails before sampling, even when the draw would have skipped that
host. Verify the same case and seed with an extra copy of a compiler.
Adding a copy must change neither the host draw nor the version draw.
For a changed sampling algorithm, compare actual assignments with
independent replay examples. Keep the scope, phase, corpus, case name,
pool order and seed together when reproducing a difference. Record the
runner revision. Reproduce a particular failure by selecting the case and
tools explicitly. Changing the sampler may change which work a seed draws.
Check that different UTF-8 names and different corpora can draw independently.

### Check local discovery

When suites share a planning pass, probe each host and helper combination
once per source of tools. Keep verified pins separate from local discovery.
Apply version bounds and sampling independently to each suite. Check that
a fresh command observes a changed installation and compare full previews
under fixed seeds before and after optimizing discovery.

Inspect the Rust planner's local tool choices independently of the
shell gate. For example, from the repository root run

```sh
ci/target/debug/kio-ci exec cargo run --locked --manifest-path ci/Cargo.toml --example discover -- js@es2020,ts,rust
```

The example probes installed tools without installing anything. It
shows compatible versions, then one assignment per generation for a
single example case with seed zero. It does not execute the case or
verify provisioning pins. Expect locked QuickJS for ordinary JS.
For TS, check that the reported version belongs to `tsc`. To reproduce
a particular checker choice, replace `ts` with `ts@VERSION` using a
version from the inventory. A missing exact version must fail.

If a version is absent, check the baseline bounds, tool directories
and required companions. Reproduce helper conflicts with
`ci/target/debug/kio-ci exec cargo test --locked --manifest-path ci/Cargo.toml --test discovery`.
Apply the prepared environment to the worker. Reconstructing its search
path from a compiler name can silently change the selected helper.

### Inspect the tool store

Check [manager bootstrap](../../ci/README.md#install-the-tool-manager)
with two writers sharing one isolated store. Count downloads and version
probes. Reject a damaged download and a damaged installed copy before
running either. Use the real executable name even during staging because
mise also implements shims. Test the actual pinned binary separately
from the offline controls. Keep the path alone on stdout and check that
no language installs or shell profile edits appear.

Build the [native executable](#verify-standalone-commands). From a linked
worktree and its main checkout, compare `kio-ci toolchain list js,ts`.
Both should print the main checkout's store. Check a nested invocation
and an absolute `KIO_TOOLCHAINS_ROOT` override containing spaces. The
invoking checkout supplies the baseline declarations and tool locks.
An unpacked source tree uses its own root. A bare repository or a
missing primary worktree needs the explicit override.

Run `kio-ci toolchain plan ts --environment=typescript5_0` without a
manager installed. Compare it with the selected TypeScript lock and the
base Node pin. A missing TypeScript pin or a mismatched lock must fail.
Exercise Rust options, delegated GHC and Cabal versions and Linux system
prerequisites when changing the recipe. Compare the native plan with the
installer from the same checkout. Check the exact system package arguments
including each package manager prefix. Planning reads requirements, while
verification checks what is installed.

Compare the `toolchain plan --supported-set --for-tests` selections
with the planner's ordinary pinned endpoints, plus the current Node
host. Use the same baseline declarations for both. Check the portability
set independently on all three platforms. Test both equal and distinct
endpoints, and reject incompatible choices before any installation.
Include a first valid group followed by an unlocked group.

Run `kio-ci toolchain install ts` and the same command with
`--environment=typescript5_0` concurrently in an isolated store.
Check that one waits, both select their own checker, and the second
reuses the shared Node install. Repeat with an altered configuration
snapshot, a failed installer and a missing executable after an apparent
success. Each must fail without leaving the setup lock held. Invalid
selections must fail before creating the store.

Exercise the release installer on each supported platform. Bootstrap
the launcher outside the fresh store. Check that `toolchain test-install`
rejects existing stores, preserves earlier receipts and records a failed
installation. Verify that each pass compiles or runs the examples with the
selected tools, including the TypeScript checker and Pyright. Both workflow
adapters must propagate failure through logging and retain the evidence.

Compare `kio-ci toolchain key ts` from two checkouts with the same
pins and store. Expect identical keys even from a nested directory.
Change the tool selection, environment, store path, lock or provisioning
code separately. Each must change the key. For a selection with helpers,
set `KIO_GENERAL_MISE_DATA_DIR` to its default and then to a different
directory. Only the latter should change the key. Neither setting should
affect a selection without helpers. Keep the key on one line and exclude
the checkout path itself. Verify restored tools independently.

Check `kio-ci toolchain verify` for the supported development set, then
`kio-ci toolchain verify ts --environment=typescript5_0` for an installed
lower endpoint. Compare actual paths and versions. Repeat against an
empty store and confirm the failure leaves the store absent. A local
version in the listing cannot satisfy a missing managed pin. Run with a deliberately wrong version and
with a link to a different tool's installation. Both must fail before
starting the workload. Check a missing companion, a missing Rust
component and a shadowing executable in the manager directory. Corrupt
the cached mise and rustup binaries in isolated stores. Verify the digest
check prevents either program from starting. Keep the
historical Node check on Linux x64, separate from ordinary QuickJS cases.

From a nested directory, run the [managed commands](../../ci/README.md#inspect-host-tools)
using the path to the built launcher. Check that the Rust compiler comes
from the selected environment and that `tsc` finds the paired Node.
Exercise `exec --toolchain=js --helpers=tree-sitter` with the same helper
selection as `toolchain install`. Check that the helper sees the selected
Node and that replacing the helper with an external link blocks execution.
Compare the parent shell's tools before and after. Test missing or
shadowed companions and check that the command never starts. The program
and all arguments after `--` belong to the child, including empty arguments.

For the shared [workflow action](../../.github/actions/setup-toolchains/action.yml),
check both platform sets and explicit language lists. Use
`toolchain list --format=ids` for scripts. Use `toolchain list --format=local-ids`
for the container hint and check its result against a missing companion and an
incompatible tool. Pass the same resolved choices,
including helpers, to installation, environment export and cache key
generation. Exercise failed commands before accepting workflow outputs.

Compare the same selection through `toolchain env --format=sh`,
`toolchain env --format=github` and `exec --toolchain=...`. Include
the language list in each invocation. Check the program path and
version after applying the exports. Keep unsets distinct from empty
values in shell output and use empty assignments in workflow files.
Test literal quotes, spaces and dollar signs. Reject newlines before
emitting any assignments. Git Bash needs a POSIX search path, while
later Windows steps use the native one.

### Check pinned selections

Check the Rust planner with the environments installed for the checkout.
For example, the following selects every distinct ordinary endpoint, then
tests a named mix of local and verified tools.

```sh
ci/target/debug/kio-ci exec cargo run --locked --manifest-path ci/Cargo.toml --example discover -- --pinned-impls --all-impls --impl-version=both
ci/target/debug/kio-ci exec cargo run --locked --manifest-path ci/Cargo.toml --example discover -- --impls=swift@6.4.0,rust --all-impls --impl-version=both
```

Inspect the tool paths and origins. The second command fixes Swift
to the named version and selects both Rust pins. An installed copy
on PATH cannot replace a missing pin. Use `kio-ci toolchain install` with the same languages and environment
if the launcher reports a missing configuration snapshot. The example verifies and plans, without
installing tools or running corpus cases. Independent Node checks are
separate from ordinary JavaScript execution.

### Check independent hosts

The compiler inventory check also lists the fixed [host programs](../../test-data/meta/baseline-witnesses.tsv)
for each generation and their distinct pinned endpoints. Compare these
rows with [baseline previews](../../ci/README.md#check-a-generation-baseline).

```sh
ci/target/debug/kio-ci test list baseline
ci/target/debug/kio-ci test preview baseline/js/es2020
ci/target/debug/kio-ci test preview baseline/ts/v5_0
```

Use `test run` on the same path to exercise the fixture. Check a
missing `HOST_INTERFACE` marker, unknown generation, combined check
and unrelated backend override. A baseline must select only its own
program and verified environments, including on retry. Check
`baseline/js/es2020/upper` on machines without the historical runtime.
Keep the Node 14 check confined to the trusted offline program on Linux
x64 and report that coverage separately. The TS case compiles its host
with each selected checker and uses Node from that environment. Its
ES2022 driver and the ES2020 generated library have separate requirements.

### Check case discovery

To inspect case metadata without running programs, run the following
from the repository root.

```sh
ci/target/debug/kio-ci exec cargo run --locked --manifest-path ci/Cargo.toml --example cases -- test-data/goldens
ci/target/debug/kio-ci exec cargo run --locked --manifest-path ci/Cargo.toml --example cases -- test-data/emissions --hosts-required
```

The second form rejects frontend-only cases. Use that form for emissions,
castles and POCs. Use the first form for contributions, which can include
libraries with no targets. Compare the ordered paths, execution mode,
expected status, package shape, targets, known failures and baseline
eligibility with the harness before comparing sampled assignments.
`Vary` allows a private copy with a concrete baseline. `Preserve` keeps
the fixture as written. Neither label claims that the case ran.

To inspect the portability draw, use the same root as the hosted job.
The last two arguments set the cap per bucket and the seed.

```sh
ci/target/debug/kio-ci exec cargo run --locked --manifest-path ci/Cargo.toml --example cases -- test-data/goldens/00_success 100 review
```

Count `Selected` rows separately from `RequiredFailure` rows. The latter
keep known failures outside a draw or named set in scope. `Omitted`
applies to the case body. Independent compiler checks still see the
whole cohort. Check host applicability separately. A selected host
script cannot count as a compile-only pass.

Inspect compile-only routing for that draw with

```sh
ci/target/debug/kio-ci exec cargo run --locked --manifest-path ci/Cargo.toml --example cases -- test-data/goldens/00_success --compile-js 100 review
```

For every name compare the required action or exclusion with the
hosted job. Separate target-free checks and scripts from JavaScript
builds. Prime cases skip the surface test step. A sample can schedule
fewer builds than the cap. Keep the same draw when checking why.
The plan alone provides no execution evidence.

Run `ci/target/debug/kio-ci exec cargo test --locked --manifest-path ci/Cargo.toml --test corpus`
for discovery and routing controls. Exercise directory and manifest
symlinks on a system that supports them. Check that generated packages
do not enter discovery and that a missing target, conflicting execution
files or a misplaced frontend case fails before sampling.

## Teach agents to use each feature

For every new or changed CI capability, update the affected instructions
and audits in the same commit. Include automatic behavior, new defaults
and recovery paths even if no command changed. Search for callers using
the old interface, then ask which tasks the new feature makes possible.
Searching for an old flag alone misses new capabilities.

- Explain when to use the feature, what happens by default, how to
  select it when optional and how to confirm it took effect. Show a
  realistic invocation or a recognizable result. Explain effects on
  coverage, cost, retained evidence and recovery where applicable.
- For example, when storage is tight, an agent needs to know which
  filesystem to measure, what the runner can reclaim, what must survive
  for a retry and what to do if space still runs out. Follow
  [disk headroom](local-performance.md#disk-headroom) and
  [cleanup registration](cleanup.md#registration).
- Check [local runs](../skills/run-ci/SKILL.md), [container runs](../skills/run-container-ci/SKILL.md)
  and other affected skills, including release and cleanup procedures.
  Put the explanation in its owning guide and link from the decision
  point. When adding an example or caller, check it against the actual
  tools and make it discoverable from that guide.
- Apply the [command-line checks](local-ci.md#changing-the-ci-command-line-surface-updates-the-instructions-with-it)
  to affected commands. Check installation instructions, corpus guides,
  workflow files and public promises. Obtain exact wording approval
  before changing protected files.

## Verify the instructions

Follow the revised guidance from the user's task without relying on
implementation notes. Exercise the default and the new behavior, including
an applicable failure and recovery. Compare actual coverage, output and
leftover resources with the guidance. Record which platforms were tested
and where substitutes limit the evidence. Repeat this review across the
affected workflows after a migration. Use the
[local-running audit](../skills/audit-local-running-guidance/SKILL.md#ci-feature-discovery)
to check that an agent can find and use the feature.
