# Local CI

Pointer: read before running Kio's check scripts locally, invoking `cargo` through local check infrastructure, or scoping a test pass for fast feedback.

This page explains how Kio's local check infrastructure works. It does not cover third-party tool wiring; see [`local-tools.md`](local-tools.md). It does not prescribe local performance strategy; see [`local-performance.md`](local-performance.md).

When running `kio-ci` as an agent, prefer its [automation output](../../ci/README.md#follow-a-run).
For a normal `test run`, read the selection, failures, retry commands
and summary on stderr first. Check the exit status. Keep stdout available
for a specific successful result or requested data such as `--show-output`.
Use `--detailed` when you need individual starts or results as they happen.
For a long run, use `--keep-logs` and read only new events or the check
log you need. Successful results can span many lines and appear in stdout,
`run.log` and the individual logs. Avoid loading all three into context.
Use the command’s data format when available, for example
`toolchain list --format=local-ids` for discovery. Preserve the exact command
when reproducing a display or timing issue.

For instruction budgets, golden exit codes or skill headers, see
[individual repository checks](ci-development.md#run-individual-repository-checks).
Keep these focused runs distinct from a complete gate.

For individual JavaScript portability checks, use the
[native compile path](ci-development.md#compile-a-named-success-case).
Keep compile-only results separate from host execution.
To inspect the portability selections, run `kio-ci test profile show macos-ci`
or `kio-ci test profile show windows-ci`. Use
`--case-coverage=golden-compile:all` for the hosted full compile sweep.
On macOS `--all-cases` also expands the castle sample.

For [regular goldens](../../ci/README.md#run-regular-goldens), preview
`kio-ci test preview goldens --sample-cases=2 --case-seed=review --impls=js`
before a sampled run. The cap applies per exit-code bucket. Even a small
sample still lints the entire suite. Use `--lint-only` on a named case
to repeat just those checks. Use `--also-lint` to include them in a named
golden run. Use `--compare-kio-prime` to compare both routes to host code.

For [generated host code](../../ci/README.md#check-generated-host-code),
use `kio-ci test run emissions/BACKEND/NAME --impls=BACKEND`.
A source-only replay omits the client and its assertions.

To exercise a proof-of-concept package and its demo, run
`kio-ci test run poc/NAME --impls=js` with the affected host in place
of `js`. The [POC checks](../../ci/README.md#check-proof-of-concept-packages)
also support a source-only replay.

## Scope of optional checks

For an audit, follow the [selected mode](../skills/audit/SKILL.md#choose-a-mode).
For a broad test run, check the owning procedures for applicable slow or
expensive optional checks. If the requested
scope leaves their inclusion unclear, ask once, grouping the choices and
explaining what each would establish and its likely cost. Record the answer
with the run plan. Use an existing explicit choice directly. When adding an
expensive optional check, list it in the procedure where people choose their
coverage, with its purpose and cost, so it is included in this discussion.

In every audit mode, report expensive omissions even when their exclusion
follows the normal procedure. Give the measured elapsed time of a
comparable run or an estimate with its basis. Identify the workload
and environment, including relevant tool versions, machine, cache
warmth, concurrency and setup. Separate retries and repairs when
possible. For a partial run, say how much useful work finished and
how you estimated the remainder. If a credible estimate is unavailable,
explain what is missing. Do not start an expensive run just to price it.

## Test determinism

When adding or changing tests or harness assertions, apply
[`TESTING.md` § Deterministic tests](../../TESTING.md#deterministic-tests).
Ordinary tests must not use elapsed CPU/wall time as their correctness oracle
or sleeps as synchronization. Use observable state, explicit synchronization,
controlled clocks, and deterministic work/shape checks as appropriate; retain
generous hang safeguards and separately justified blowup-regression bounds.

The corpus harness sets `KIO_DEBUG_CORPUS_WARNING_REPORT` on individual
compiler processes to collect package-relative warning subjects and check strict
status. The compiler records each successfully checked package root. The private
report uses JSON strings for Unicode paths and tagged Unix bytes or Windows
UTF-16 code units for other paths. The harness checks outstanding source roots
and validates intentional diagnostics against the case's exact warning
expectations. Only a command that recompiles
unchanged emitted Kio′ is marked `KIO_TEST_WARNING_INPUT=emitted-prime`.
The harness suppresses all four unused-source warning kinds on that command
and sets the private report scope to operational-only. Its operational warnings
remain strict. Authored or edited Kio′ receives the full inventory. See [the corpus
contract](../../TESTING.md#corpus-and-expected-output-maintenance).

The fallback check of a castle's authored workdir can reuse typed modules
from its baseline run and other castles in the same harness invocation.
Selected and sampled-out castles each produce a strict warning report at the
authored root. Auxiliary roots and cases with explicit warning expectations
use the uncached fallback.

A golden selected for both the regular and dynamic Kio′ suites has a
separate warning report in each suite. Lint still checks the authored
source when sampling skips the dynamic run. If the suite has no report
for an authored root, the harness runs `kio check` there. Compiler
invocations can share cached typed modules within a run.

## CI scheduling requirements

Scheduling changes are judged on reliable completion and end-to-end elapsed
time together, not CPU occupancy or peak concurrency alone:

- **Avoid resource exhaustion.** Out-of-memory kills, sustained swapping and
  exhausted temporary storage are failures to investigate, not normal feedback
  for finding concurrency limits. Account for participating work across
  worktrees and leave headroom for compiler growth and other processes. The
  existing [admission policy](../../ci/infra/kio-ci-scheduler-rs/README.md#omitted-compiler-capacity)
  is best-effort, not a universal OOM guarantee; report its unprotected cases
  rather than claiming that a memory estimate bounds them.
- **Preserve useful parallelism and progress.** Do not solve pressure by
  serializing unrelated cheap work or leaving capacity unused after pressure
  clears. Preserve fair admission, cancellation and crash recovery; a large
  request must neither block all eligible work nor starve indefinitely.
- **Separate ordering from resource limits.** Native `kio-ci test run`
  can use [local job timings](ci-development.md#scheduling-history) to
  order ready jobs. Use `--no-history` for hosted runs and controlled
  comparisons unless measuring history itself. Determine admission from live capacity and
  coordination across clients. Never reuse a prior worker limit or infer
  memory headroom from elapsed times. Never run extra compiles to train
  a predictor or commit machine observations.
- **Keep overhead proportionate.** Count feature collection, observation,
  model updates and compiler preparation in the elapsed-time cost. A full-matrix
  improvement must not meaningfully slow the ordinary sampled gate. Use matched
  workloads, tool identities and cache conditions as described in
  [local-performance.md](local-performance.md#machine-shape-and-contention);
  report uncertainty and any residual slowdown. Avoid a new dependency or
  analysis framework without measured benefit.
- **Keep coverage and results unchanged.** Scheduling may change when work
  runs, never which required checks run or whether failures count. Keep one
  shared scheduling architecture with portable platform adapters, explicit
  fixed overrides and diagnosable waits. Validate policy with deterministic
  tests; performance measurements are separate from test pass/fail timing.

These are acceptance criteria for scheduling work, not a claim that the current
scheduler predicts every allocation. Keep measurements and their limits in
[`evidence/ci-performance.md`](../../evidence/ci-performance.md); do not turn a
machine-specific timing target into a universal CI deadline.

## End-to-end sweeps

Use `kio-ci test preview` to inspect the local gate. With no arguments,
`kio-ci test run` selects the standard checks for this platform, discovers
compatible tools, and samples one applicable backend per case. Use
`--all-impls` to exercise all selected backends. It can be much cheaper
to name the affected checks or cases when doing this. The [test profiles](../../TESTING.md#selecting-native-checks)
show how to reproduce hosted jobs and the exhaustive selection.

For pinned runs, inspect `kio-ci toolchain plan --supported-set --for-tests`.
To see the full pool on a host with a smaller supported set, run
`kio-ci toolchain plan js,ts,python,rust,go,java,swift,haskell --for-tests`.
Check prerequisites before replacing `plan` with `install`. Verify actual
versions and coverage on the runner. On Linux, install `--core --supported-set`
for development and helpers, then `--supported-set --for-tests` for all
additional test versions. Export the development environment. Workers
select their own pinned versions from the same store.

Use the standard inventory for Linux and local checks, including
[proof verification](../../verification/README.md) on Linux and macOS.
Register a new standard check once and verify its inclusion in the
default preview. Keep platform exclusions visible. The macOS and
Windows jobs run selected portability checks.

For each baseline, `--impl-version=any|sample|lower|upper|both` controls the
tool versions. `any` draws a compatible version from PATH and installed mise
tools. Discovery tries compatible helpers in search order. For example, a
broken Node on PATH can give way to an installed Node that runs the selected
TypeScript checker. Each selected environment is prepared once before workers
start. Keep tool-specific settings, such as Java’s `JAVA_HOME` and Swift’s
`SDKROOT`, with discovery or pinned provisioning. Workers load the prepared
environment before capturing compiler commands.
`sample` draws a pinned endpoint. `lower` tests the floor and `upper`
tests the ceiling if bounded, otherwise the latest pin for the implementation.
`both` exercises each distinct endpoint once. See [tool versions](../../TESTING.md#tool-versions)
for missing tools, source preservation, embedded QuickJS and native witnesses.
When the [preparation plan](../skills/prepare-commits/SKILL.md#check-recent-validation)
includes a broad local release run, require the complete pinned pool with
`--pinned-impls --impl-version=sample`. Use `--sample-impls` for the normal
broad gate or `--all-impls` for every applicable backend. Neither option caps ordinary cases. To sample
cases as well, add `--sample-cases`. Report independent verifier coverage
separately. Apply the [repair policy](../skills/publish-release/SKILL.md#repairing-an-unreleased-candidate)
when the candidate changes.

GitHub CI uses two layers. Linux runs directly on the hosted Ubuntu runner, with mise installing the complete eight-backend tool pool from the shared root pins. Scheduled and default manual runs use `kio-ci test run --profile=linux-ci --no-history --scheduler-stats`: one applicable regular implementation per selected case, plus the separately selected direct-Prime and dynamic-Prime verifier rows. Case sampling is independent of implementation sampling. The dynamic differential's eligible cases all belong to `00_success`, so its existing seeded per-bucket cap of 10 selects 10 cases total; the eligibility lint rejects markers outside that bucket. `workflow_dispatch` exposes independent `implementation_coverage=full` and `case_coverage=full` opt-ins. Full implementation coverage changes the per-case multiplicity; full case coverage removes case narrowing, including the dynamic differential's 10-case cap. Neither changes local command defaults. Locally regular goldens, direct Prime, POC, and emissions default to all cases, while dynamic Prime samples 50 per bucket; see § Scoping a test pass.

The ordinary hosted runtime caps are 100 per top-level bucket for regular and direct-Prime goldens, 10 each for POCs, castles, and contrib, 10 total for the success-only dynamic-Prime differential, and one emission case per backend bucket. Cases outside the runtime sample retain their source checks. Known-failing reproducers still run. Generation is a separate axis: the generative job still creates 200 programs, checks each frontend rejection, and runs each valid program on an applicable implementation; `--sample-cases` does not reduce its batch. Ordinary loader goldens and the loader POC remain under their owning corpus policy, not the dynamic verifier's sampled policy.

macOS and Windows build `kio-ci` from the checkout, install
`--portability-set` and run their [portability profiles](../../ci/README.md#reproduce-the-compiler-portability-checks)
with `--no-history`. Both exercise the scheduler and select up to 100
seeded `00_success` cases. The compile sweep tests and builds for JavaScript
without executing the emitted program. Selected frontend cases run their
declared compiler-only checks. A full dispatch expands only this sweep.
Check the preview for excluded host scripts.

The Mac profile also runs the full compiler tests, the Kiodoc fixtures,
validation and formatting checks for `docs/`, LSP checks and five
castles on JavaScript, TypeScript, Rust and Swift. Windows runs
library tests and a smoke package through `kio check`, `kio test` and
`kio build` for all targets. It does not run generated host code.

Scheduled runs and a manual dispatch with default `platforms=all` start Linux, macOS and Windows. A manual `platforms=linux`, `macos`, or `windows` dispatch starts only the selected platform job; `platforms=portability` starts macOS and Windows without the Linux gate. The portability matrix is selected before runner allocation, so a Windows-only retry does not allocate macOS or Linux runners. `implementation_coverage` applies to Linux whenever selected; `case_coverage` applies to Linux and the portability golden compile checks. The workflow concurrency key includes the selected platform set, so a Windows-only retry does not cancel a Linux-only run on the same ref. Different selections can overlap on a platform (`all` and `windows`, for example); avoid concurrent overlapping selections unless that duplicated work is intentional. A new dispatch with the same selection and ref still cancels its prior in-progress run.

The optional manual `case_seed` input forwards `--case-seed` to the Linux
gate, macOS castle sample, and portability golden compile checks. Leaving it
blank retains the default draw from the GitHub run ID and attempt. Supplying
a previously logged seed replays the selection on the dispatched ref when
the case inventory and cap match; it changes neither coverage axis nor the
macOS castle sample's five-case cap and JS / TS / Rust / Swift pool.

The Linux job uses `--pinned-impls` to require the complete backend
pool. This is independent of how many hosts and cases it draws. See
`kio-ci test profile show linux-ci` for the expanded command.
For the exact setup, follow [the installer](../../INSTALL.md#build-and-check)
and the [toolchain policy](local-tools.md#toolchain-provisioning-policy).
Each job bootstraps its own launcher. The `toolchain env` export for
GitHub applies to later steps. Linux includes the general core helpers.
The portability jobs select only their platform's tools. Keep their SDK
and executable origins intact.

Cargo invocations in `ci/` use the `dev` or `test` profile (output under
`target/debug/`). The shared corpus-tool helper uses dev opt-level 2 for `kio-lang`
and `blake3` when building the shared pair (`kio` and `kio-prime`). It keeps debug assertions and overflow checks enabled.
This also covers editor and subprocess tests using those snapshots.
The [runner manifest](../../ci/infra/kio-test-runner-rs/Cargo.toml)
optimizes `blake3` for cache keys and `rquickjs-sys` for interpreter
stack use. These settings apply to runner builds and tests. They
leave host compiler flags and the runner's debug checks alone.
The all-features `kio-rs` hygiene test keeps debug assertions and overflow
checks in both [profiles](../../ci/README.md#scheduling-history). It uses
the ordinary test profile in low-memory mode and on machines with at
most 8 GiB in automatic mode. Otherwise it optimizes only `kio-lang`.
Ordinary `kio-rs` builds and tests, Clippy and release profiles are unchanged.
The persistent per-tool targets retain these artifacts across invocations;
no additional named profile or dependency tree is introduced. Reach for
`--release` only when measuring or shipping a real artifact.

The native scheduler uses the primary checkout's
[machine directory](scratchpad.md#ci-machines), so linked worktrees coordinate even when a focused corpus command or top-level
`kio-ci exec cargo` invocation starts outside `kio-ci test run`. Default work capacity is
the host's `std::thread::available_parallelism`; omit `--jobs` in ordinary use.
Compiler capacity starts in automatic mode. The active queue retains any
operator setting when a new run omits `--scheduler-compiler-jobs`.
For shared CPU and memory feedback see the scheduler's
[policy](../../ci/infra/kio-ci-scheduler-rs/README.md#omitted-compiler-capacity).
The same resource policy
and queue state machine run on Linux, macOS, and Windows. `kio-ci watch-builds`
queues each build through `kio-ci exec cargo build` and releases the slot
between builds. For automatic and explicit Cargo serialization see
[shared scheduling](local-tools.md#scheduler-native-cargo-serialization).

### Shared work, Cargo, and compiler admission

The scheduler has three independent resources:

- `work` admits corpus and other CI units. Standalone top-level Cargo does not
  consume this resource, so a queue of build requests cannot block fresh corpus
  admission. Cargo invoked by an already-scheduled worker retains that worker's
  existing work lease.
- `cargo` is a capacity-one serialization resource shared across worktrees for top-level
  repository Cargo commands. On machines with at most 8 GiB,
  `kio-ci exec cargo` and `kio-ci exec -- cargo` request it automatically.
  Running Cargo directly bypasses the queue. `KIO_CI_SERIALIZE_CARGO=1` requests
  the permit regardless of capacity. The shared corpus-tool helper
  always requests it. Cargo subprocesses,
  emitted projects, and fixture crates remain direct and do not recursively
  reacquire repository resources.
- `compiler` caps admitted compiler-producing invocations across participating
  worktrees. Each compiler-producing Kio command and each native-runner,
  host-doc, or custom-script compiler command consumes one permit. A top-level
  Cargo invocation consumes one permit around Cargo as a whole; admission does
  not count or cap Cargo's individual `rustc` children.
  A numeric queue setting replaces the adaptive target.

Resources are acquired only in `work -> cargo -> compiler` order; omitted
resources do not disturb that order. Every fixed client publishes its requested
cap. Admission uses the smallest fixed cap among active and pending clients, so
starting a run with a lower setting stops new admission immediately and lets
existing work drain to the smaller limit. An adaptive client publishes its
available CPU ceiling; feedback selects the target within live CPU and fixed
ceilings.

`--jobs=N` limits workers in this run only. Use `--jobs=1` to run a
series of checks one at a time while sibling runs keep using the other
slots. `--scheduler-compiler-jobs=N` sets the compiler limit across
participating worktrees once at startup. Inspect `kio-ci scheduler status`
before changing a live queue with `kio-ci scheduler set --compiler-jobs=N`.
Use `--compiler-jobs=auto` on that command to restore adaptive admission.
The override expires after the last participating run and request exit.
A live run reports observed changes and omits mixed settings from history.

Native compile adapters classify their complete local source closure before
admission. Known inputs of at least 6 MiB request the extra one-tree precaution;
smaller or unmeasured inputs retain ordinary admission with Kio/Cargo within
aggregate capacity. Only precaution waiters blocked by an active precaution
tree are bypassed; they regain FIFO priority when that tree drains. Descendants
reuse their ancestor's class without upgrading it, so Cargo and other mixed
compile/execution trees remain outside this extra bound. The scheduler
[resource policy](../../ci/infra/kio-ci-scheduler-rs/README.md#resources-and-acquisition-order)
owns the exact classification and inheritance contract. Changing the claim
protocol requires drained clients and coherent scheduler/runner rebuilds, not
live state deletion.

The launcher and linked helpers use the same Rust scheduler. The
default state directory is `scratchpad/ci/<machine>/scheduler/` in the
primary checkout. Drain active clients before switching locations. Leave `KIO_CI_SCHEDULE_DIR` unset unless coordinating an
explicit shared root or isolating a test. Do not edit claims or delete
live state to unblock a queue.

A parent holding a permit can delegate work inside its budget. Check
one-slot reentry and cancellation in [scheduler tests](../../ci/README.md#check-the-scheduler).
For scheduling and process lifetime details see the
[scheduler reference](../../ci/infra/kio-ci-scheduler-rs/README.md).

For a [memory comparison](../../ci/README.md#scheduling-history),
run the same case with `--memory=normal` and `--memory=low`. Check
the reported compiler settings and cache state. The Java runner can
reduce the footprint of `javac` on HotSpot. For compiler
tests, check the profile and Cargo parallelism reported at startup. Check both the
shared admission count and the work inside each compiler invocation.
Use recorded peaks to assess overlap and direct permit waits to diagnose
lost capacity. A missing sample says nothing about the size of a job.
Keep ordinary runs automatic. Use `--scheduler-compiler-jobs` only for an
explicit [resource constraint or diagnostic](local-performance.md#machine-shape-and-contention).

Keep the foreground runner responsible for supervision. Cancellation
must reach descendants, including commands launched by custom scripts.
Treat an unconfirmed drain as a reason to retain the affected directory
and check for survivors before cleanup. Test Unix process groups and
Windows Jobs on their respective platforms.

The scheduler binary and native runners use the same Rust admission engine and
disk protocol for every resource:

```text
<KIO_CI_SCHEDULE_DIR>/<resource>/
  state.lock
  claims/
    <immutable-id>.lease
    <immutable-id>.pending | <immutable-id>.active
```

The identifier carries protocol version, live ticket, claim kind, and requested
capacity; the locked lease itself is zero length. Pending and active state use
separate markers so the scheduler never needs to read, truncate, or rename a
file while another process holds it locked. Activation creates `active` before
removing `pending`; if both survive an interruption, active wins. A scan under
`state.lock` proves liveness with a non-blocking lease-lock attempt and removes
only stale records. Unknown live protocol records fail closed. Tickets derive
from live claims rather than a persistent rewritten counter.

Admission belongs to the complete launched process tree. On Unix, descendants
inherit inventoried private lease descriptors, so killing only a runner or
supervisor does not release capacity while a compiler survives. The
Unix invocation itself waits only for the leader and returns its status; the
inherited descriptor keeps later admission blocked until the last descendant
closes it. A closed caller stdin remains genuinely closed. On Windows, the
scheduler creates the child suspended, assigns it to a
kill-on-close Job Object before user code runs, resumes it, and waits for the
Job's active-process count to reach zero. Assignment, resume, incompatible
nested-Job, or drain failures fail closed. The Kio Job allows explicit
breakaway only for the readiness hook; ordinary admitted commands do not ask
for it. This is cooperative resource control, not a security sandbox: a child
that deliberately requests breakaway can escape, and an enclosing host Job may
forbid breakaway. A closed caller stdin is mapped to `NUL`, preserving EOF
semantics without passing an invalid native handle.

The [foreground tool launcher](ci-development.md#verify-standalone-commands)
owns compiler-cache readiness. Check the configured wrapper before builds.
For sccache, set `SCCACHE_IDLE_TIMEOUT=0` and run `sccache --dist-status`.
`--show-stats` cannot establish readiness. A wrapper hidden in Cargo
configuration still needs the session check. Do not stop or restart the
daemon during a build. Keep readiness probes outside any process tree
whose lifetime would be extended by starting the daemon. See
[compiler cache](local-tools.md#compiler-cache).

Run `kio-ci test run scheduler-self-test scheduler-tests` to exercise
supervision and the scheduler crate. Verify each supported OS directly.
The scheduler's generic readiness hook starts the requested probe after
admission. The launcher chooses the tool and its arguments.

Policy and crash-transition tests are platform-neutral. Native Unix tests prove
descriptor inheritance and admission retention beyond leader exit. Native
Windows tests prove suspended assignment, cooperative cancellation,
supervisor-death cleanup, breakaway, and complete descendant draining; the
deterministic `scheduler_job_nests_inside_an_outer_job` test creates a real
enclosing Job and then exercises the scheduler's nested Job.
Cross-target compilation is compile evidence only; it cannot prove those kernel semantics
and is not credited as native evidence.

Adaptive compiler admission starts conservatively, grows with queued demand
and observed aggregate headroom, and stops additional admission under observed
memory pressure while a compiler lease remains active. Clients honor the
minimum live CPU ceiling, feedback target, and explicit fixed capacity. A numeric
`--scheduler-compiler-jobs=<N>` remains an operator-selected fixed override. Feedback is
best effort, not a per-command memory reservation or an OOM guarantee. The
scheduler neither classifies compiler names nor suspends or terminates holders
in response to pressure.

In Linux containers, check the visible parent cgroups too. A worker
can have no limit of its own while its parent has little memory left.
The scheduler uses the tightest visible remaining budget. A shared
memory event alone cannot identify which child failed.

Use [`kio-ci cache info`](../../ci/README.md#inspect-shared-runner-caches)
to inspect persistent runner artifacts. For disk pressure follow
[Caches and generated output](../skills/free-disk-space/SKILL.md#shared-test-runner-artifact-cache).
Check the suite, backend and any directory override before a preview.

The runner build cache receives compiler admission as an injected capability;
cache code does not read scheduler environment variables. After its per-key
lock and second cache probe, a miss hands the capability to the adapter; staging
and publication hold no permit. The adapter acquires immediately around each
actual compiler command, so Swift's two-step build releases between its two
`swiftc` calls. Warm hits and same-key waiters take no compiler slot.
Cache-disabled runner paths and direct/coexist compiler invocations acquire at
the same command boundary. The sole policy implementation lives in
`ci/infra/kio-ci-scheduler-rs/src/compiler_admission.rs`. Keep the launcher,
library clients, disk protocol and process-tree tests aligned.

The native compiler proxies share a private launcher snapshot within
a tool directory when hard links are available. Each copy reads the resolved compiler and checkout paths
beside its executable, independently of the script's working directory.
The [proxy controls](ci-development.md#check-corpus-tool-preparation) test
admission and the warning and law checks through child processes.

Case scripts receive the selected Kio compiler through the proxy. Use
the documented command names for host tools and keep verification
attached to the process that actually produced the output. See
[case execution](ci-development.md#adding-or-changing-a-case-execution-mode).
The launcher uses Brush for scripts and handles explicit case markers
directly. Never infer a marker from the spelling of a shell command.

Keep mutable targets and published snapshots distinct. Never have a
worker execute a binary from a path another build can replace.

Corpus, integration and proof checks share a private pair of executables
from one build using the distribution features plus `prime`, with defaults
off. The [build checks](ci-development.md#check-corpus-tool-preparation)
confirm feature parity. The all-features Rust hygiene suite receives the
same pair through `KIO_DEBUG_TEST_KIO_BIN` and `KIO_DEBUG_TEST_KIO_PRIME_BIN`.
The website orchestrator exports its snapshot as `KIO_BIN` for example checks
and documentation generation. It schedules `npm run check:examples`
and `npm run build` from outside the site. The standalone site calls
wasm-pack directly and uses Cargo for documentation when `KIO_BIN` is unset.
Every compiler subprocess integration harness uses the shared test-only
selection helper. Direct Cargo test invocations without an override use the
corresponding ordinary `CARGO_BIN_EXE_kio` or `CARGO_BIN_EXE_kio-prime` path.

Avoid a full hygiene run as a prewarm. It repeats tests and holds up
work that could otherwise start independently.

### A full run is expensive — scope its invocation, and do not reflex-kill it

Check the [recent validation decision](../skills/prepare-commits/SKILL.md#check-recent-validation)
and use the smallest run that covers the change. Before an effectively
corpus-wide full matrix, explain the risk, case counts, host pool,
versions and independent verifier coverage. Obtain explicit direction.
Splitting that work into smaller commands does not change its scope.

If a long run appears idle, inspect progress, active children and resource
pressure first. Reuse completed checks on unchanged inputs. Cancel only
when there is a reason, such as stale inputs, confirmed resource exhaustion
or a user request. After an interruption check for surviving processes
and preserve the evidence before restarting.

## Local gate coverage

Use [run-ci](../skills/run-ci/SKILL.md) to select and follow local checks.
For a container on this machine or over SSH, use
[run-container-ci](../skills/run-container-ci/SKILL.md) with the requested scope.

- The ordinary local gate runs the standard checks for this platform
  with discovered compatible tools and one applicable host per case.
  Inspect `kio-ci test preview` and report the pool and actual coverage.
- Exercise changes to a backend on that backend. Changes shared by
  several backends require tests on each affected target. Use a suitable
  [container](../skills/run-container-ci/SKILL.md) for tools missing here.
- For each new or behaviorally changed golden, use its exact path with
  `--also-lint`. For host builds add `--pinned-impls --all-impls` and, when
  the package can generate host code, `--compare-kio-prime`. Do not select a
  host for a frontend verdict alone. Check the direct and dynamic Kio′
  results where applicable. Never pass a group sampling flag to a
  named case. Run changed emissions on their actual host.
- Use `golden-compile` for compilation to JavaScript without executing
  host clients. Marked frontend cases run once per selected compiler.
  Keep `UNKNOWN_BUILD_TARGET` restricted to custom build errors with a
  declared target list and expected exit 40.
- Keep the ordinary dynamic sample and exercise exact cases for any
  loader risk. Request wider coverage for risks the sample cannot address.
  See [scoping](#scoping-a-test-pass).

An excessively expensive dynamic stress run may use the documented
[`SKIP_DYN_LOAD_PRIME` exception](../../TESTING.md#stress-and-semantic-coverage),
with bounded cost evidence, a reasoned marker and retained compact dynamic
semantic coverage. This is not a backend opt-out or a waiver for an interpreter
defect. The normal exact-case gate still covers every applicable row of the
stress case and its new or behaviorally edited semantic companions; it does
not require running a deliberately excluded dynamic stress row.

### Running from macOS

Start ordinary checks natively. Use `kio-ci test run` to draw one
available backend per case, or add `--all-impls` to run every available
backend. Check the reported tools and cover each affected backend explicitly.
Before a broad run, use `kio-ci toolchain verify --core` in the gate
environment. This includes the pinned Lean and Verus releases.

Use `--keep-logs=DIR` and retain the revision, command and seeds. After a
disconnect, check whether the original run is alive before restarting it. Use
its exit status and per-check logs to distinguish completed work from
unfinished checks. Preserve successful results when rerunning a failed check
on the same inputs.

On Apple Silicon, prefer native ARM64 when using Linux. If a required tool or
version is unavailable there, isolate that check in a suitable environment
and report the architecture actually tested. Translation can change which
executable the operating system reports.

### Proof-carrying bulk corpus migrations

A large source diff neither weakens coverage nor automatically requires every
case on every backend. Separate new feature/regression fixtures from ordinary
cases that merely adopt authorized syntax or receive regenerated dependencies.
Their presence in the same batch does not make every adopter a behavioral edit.

Before applying a bulk transformation, record its rule and canonical-owner
inventory. Review evidence accounts for each changed owner and every derived
or symlink-reached occurrence. Classify rows as behavioral, migration-only,
shared-copy-only, or uncertain, with the applicable evidence. Edit canonical
owners and regenerate dependencies normally; copies are not independent sources.
An unchanged intended result alone is insufficient: the evidence must establish
that the transformation preserves what the case exercises.

Use evidence appropriate to the transformation, not a mandatory full-corpus
before/after compiler campaign:

- A deterministic syntax migration identifies the settled old/new mapping,
  preserves resolved providers and semantic argument slots, accounts for every
  transformed occurrence, and checks that unrelated bodies and case contracts
  remain unchanged. Reviewed transformation rules, per-owner applicability
  checks, inverse/structural comparisons and focused semantic controls can
  establish this; a text replacement count alone cannot.
- Incidental canonical reformatting retains formatter fixed-point evidence.
  A fixture whose spelling, comments or positions are themselves asserted is
  behavioral when that assertion changes.
- Inference-sensitive rewrites need semantic comparisons of the affected
  inferred types, resolved slots or validated backend-neutral artifacts; do not
  infer equivalence from similar text. Apply those comparisons to the relevant
  uncertainty, not automatically to every ordinary spelling migration.
- Expected-error migrations preserve the intended defect, diagnostic subject
  and exit category. Replacing the defect with a syntax failure is not
  equivalence. Examples teaching the changed syntax need content review, but
  being a teaching example alone does not imply backend behavior changed.

Migration-only rows retain expected results, stderr policies, runner contracts,
target applicability and intent. Manifest or harness edits need explicit
classification: a mechanical source spelling in a manifest can be migration-
only; changed metadata, routing, capabilities or oracles are behavioral.

Classify compiler/backend/codegen interactions per slice. Changes to parsing,
inference, lowering or execution that can alter a migration's meaning need
focused coverage of that interaction and broader affected-backend coverage
where justified. Merely sharing a commit or batch with compiler work does not
disqualify every migration row. Conversely, a genuine semantic/backend change
cannot be hidden inside a migration label.

Coverage has two parts:

1. Use each affected corpus's normal harness, with `--sample-impls` for matrix
   coverage. The baseline `kio-ci test run` runs ordinary goldens and
   direct Prime whole. Retain normal sampling for migration-only rows in
   sampled-by-default corpora/leaves, adding exact controls for each affected
   behavior or phase boundary. Broad dynamic-Prime coverage follows the
   risk-based rule above, not the count of mechanically touched sources.
2. Follow [local gate coverage](#local-gate-coverage) for every new or
   behaviorally changed golden. Run exact paths on the full applicable
   matrix for a bounded set of representatives covering distinct migration risks:
   transformation, source/artifact kind, retained error path, positional
   boundary, runner route and backend applicability. Cover interactions that
   can affect behavior; do not multiply independent dimensions into a
   mechanical cross-product. Record why the chosen cases cover the risks and
   which existing results already discharge them. Conflicting case policies
   or raw harness sampling overrides must not prune these exact obligations.

Stacked migrations retain distinct claims and inventories, but share valid
evidence where their interactions are covered. Later changes invalidate the
evidence they affect, not unrelated completed cases. A format-only correction
can retain runtime evidence when review establishes token equivalence and the
subject is not formatting; the affected formatting check still runs again.

Uncertain rows remain unresolved until diagnosed; missing proof is neither a
waiver nor an automatic instruction to run the entire inventory on every
backend. Identify the uncertain transformation or interaction, inspect it and
run the smallest useful diagnostic. Actual behavioral edits receive exact full
coverage, and divergence broadens the implicated cohort. Preserve failing
tests and fix bugs rather than masking them. If the resulting proposal is
effectively corpus-wide full-matrix work, use the pre-launch checkpoint above.

### When focused checks suffice

Use this table when the change is narrow enough that the affected check surface can be named directly. When the boundary is unclear, choose broader coverage.

| Change shape | Narrow coverage that usually gates it | Escalate when |
| --- | --- | --- |
| `test-data/` case source only | Run exact case paths. For new or behaviorally changed goldens, follow [local gate coverage](#local-gate-coverage) for lint, host selection and Kio′ checks. Reviewed mechanical migrations use bounded full-matrix representatives plus normal harness coverage; see the classification and sampling rules above. Every emission uses its exact `<backend>/<case>` filter. For other corpora, choose impl coverage from the behavior under test. Resolve symlinked root modules when mapping affected cases. | Changed runner/expected-output contracts, backend applicability, shared harness assumptions or compiler behavior affect the slice; unresolved migration evidence or divergence requires diagnosis and proportionate broadening. |
| Prose-only `docs/`, `specs/`, or `ai/` guidance | Run the relevant markdown, skill, topic, or drift check for that area. | The prose changes a test contract, CLI contract, language behavior, or backend behavior; then run the checks for that contract too. |
| Repo configuration only | Run the specific `kio-ci test run repo-lint/NAME` check that owns the configuration. | The config changes how other checks execute, select files, or publish artifacts. |
| Website rendering, browser REPL, or worker/WASM integration | Website unit/static checks and `npm run browser:smoke` against the existing candidate dist. `npm run check:history-site` is the focused static fixture check; `npm run browser:history` pairs its one fixture build with rendered version navigation. For visible changes, capture changed pages through `npm run browser:capture` and actually inspect desktop/narrow content and surrounding layout. | `kio-ci test run website-e2e` builds the production site once, checks artifacts, then runs the same real-browser smoke. Its history check uses one separate tiny fixture build for both static and browser assertions, without Rust/WASM compilation. Screenshots and an agent visual review are change-scoped, not CI prerequisites. |
| `kio-rs/`, harnesses, orchestrators, per-case checks, or `ci/infra/` runners | Prefer broader integration coverage; for harness and runner infrastructure, a scoped corpus run is rarely enough by itself. | Use `kio-ci test run` plus exact affected-backend cases for implementation-sensitive behavior. Repository-wide full-matrix coverage requires the risk argument and explicit direction from the pre-launch checkpoint above. |

When adding or changing tracked `*.dep.kio` files under `test-data/`, including
fixture directories outside `workdir/`, also run
`kio-ci test run repo-lint/dep-materialization`; the focused case harness does
not replace this inventory check. It reads paths from `HEAD`, so validate the
candidate commit. Cold-fetch inputs stay non-`.dep.kio` templates until the
case instantiates ordinary declaration filenames in private scratch.
`SKIP_DEP_MATERIALIZED` remains reserved for intentionally non-materializable
dependencies; do not seed trees that the case requires to be absent.

Before focused or broad corpus checks of materialized dependencies, commit the
candidate's intended source and dependency changes on its feature branch.
The source check compares freshly fetched files against `HEAD`, not against
their pre-run contents; staged or unstaged migrations are not a clean baseline.
Regeneration prepares that baseline and does not replace its acceptance check.

Custom `run.sh` cases execute in a private whole-case copy per invocation,
including sibling directories, untracked and ignored inputs. Keep source
checks and expected-result updates on the original. Copy after checks,
clear the copied cache and give child tools an invocation-private `TMPDIR`,
`TEMP` and `TMP`. On macOS, pass an explicit template under `TMPDIR` to
`mktemp`. Look up shared read-only inputs under `KIO_TEST_ROOT`. Do not
use cleanup traps in cases. The harness owns cleanup after the process tree
drains. Isolation does not sandbox external paths. Dependency exemptions
affect verification only.

### Language and editor-tooling preflight

Use the changed behavior and its consumers to select the focused checks below.
These entry points cover different tooling boundaries; they are not a second
broad gate or a full-backend corpus run.

When moving Rust code across feature boundaries or changing feature gates, run
the affected reduced-feature `--all-targets` checks from the owning hygiene
script, with its warning policy. A reduced `--lib` check does not compile the
test-target configuration, and an all-features pass cannot validate absent
features. Keep the configuration list in the owning script rather than copying
it into another preflight runner.

| Changed boundary | Required focused evidence |
| --- | --- |
| LSP behavior, or compiler syntax/semantics consumed by LSP | Relevant library tests plus `kio-ci test run lsp-tests`, which runs the separate `kio-rs/tests/lsp_smoke.rs` binary. A `--lib` pass does not run it. For source-generating code actions, apply the returned edit and analyse the resulting document; matching an edit string alone is insufficient. |
| Terminal REPL behavior or shared inspector logic | From `kio-rs/`, use affected library filters such as `../ci/target/debug/kio-ci exec cargo test --lib repl_core::` or `../ci/target/debug/kio-ci exec cargo test --lib repl::`, and `../ci/target/debug/kio-ci exec cargo test --test repl_smoke` for executable command/session behavior. The smoke target drives the real CLI through pipes; it bypasses interactive reedline completion and highlighting, which have separate library tests. A `--lib` pass does not run the smoke target. |
| Browser REPL wrapper or shared-core behavior consumed by it | `kio-ci test run hygiene/kio-repl-wasm` checks wrapper formatting. It uses the committed lockfile for strict Clippy, native tests and the `wasm32-unknown-unknown` build. Node tests exercise exported JS/WASM methods and serialization with `repl-core`. It uses the mise-provisioned Node and wasm-pack; wasm-pack selects the matching wasm-bindgen runner. It does not execute the browser UI or validate its embedded package. |
| Shared token classification, highlighting, TextMate or tree-sitter grammar | `kio-ci test run highlight-agreement` checks each canonical compiler dump against the stored bytes and both editor engines. Use `kio-ci test snapshots highlight-tokens <filter>` for a focused diff or add `-u` to update snapshots. The agreement check also checks shared Kiodoc rule generation and TextMate projection freshness, real-engine documentation/incremental fixtures, and bounded scanner operation counts. If tree-sitter parsing changes, also run `tree-sitter test` from `tools/tree-sitter-kio/`; token agreement does not exercise the entire parse corpus. |
| VS Code behavior, semantic-token wiring, or bundled grammar artifacts | The extension's affected tests plus `kio-ci test run vscode-e2e` on a supported host. Grammar-source agreement does not validate the shipped editor bundle; report a platform/tool skip as missing runtime evidence, not a pass. |
| Syntax/semantics used by embedded fixtures outside `.kio` files | Inspect the affected Rust/JS/TS integration fixtures and their source generators. Run their owning targets; for a Rust integration target use `../ci/target/debug/kio-ci exec cargo test --all-features --test <target>` from `kio-rs/`. A `src/`-only inventory or `--lib` selection misses `tests/`. |

Choose only applicable rows and explain omissions from the changed boundary.
Preserve each fixture's intended semantic, diagnostic, location, and cache
assertions when updating syntax; do not turn an unrelated parse failure into its
new expected result. Keep independently useful passing evidence; broaden only
for actual interactions or uncovered risk.

REPL regression goldens supplement these Cargo targets. Select affected golden
cases through the ordinary case/implementation coverage rules; running the REPL
tests does not require a whole golden-corpus or full-backend-matrix pass.

### Check local `main` before the gate

Before invoking the final `kio-ci test run` gate for a worktree-to-`main` merge, compare the worktree branch against local `main`. Do not fetch `origin/main` as part of this local merge gate. The worktree branch should contain local `main` (`git merge-base --is-ancestor main HEAD`) and have commits that local `main` does not (`git rev-list --count main..HEAD`). Run the final gate only after that local relationship is clear, then fast-forward local `main` to the checked branch.

The check applies to the integration worktree described in [`local-performance.md`](local-performance.md) § Multiple local sessions, and to any other worktree about to run the final local gate. If local `main` is ahead of the worktree branch, first bring that local `main` state into the branch and rerun the gate. If the branch is not ahead of local `main`, there is nothing to fast-forward.

### No spurious deferrals before the gate

Before running `kio-ci test run` and before merging a worktree, audit your own work for **spurious deferrals**: bits of the assigned task left half-done, hidden behind a "TODO" comment, a vague "out of scope" note, or a follow-up file you intend to file later. Assigned work is finished regardless of size. The repo-wide [`AGENTS.md`](../../AGENTS.md) § Universal rules "No partial implementations" rule is the canonical statement; this section names the moment to check.

If a piece genuinely must defer — the host language fundamentally cannot express it, an unrelated tracked bug blocks it, the design surfaced a question the user must answer — surface it to the user and get explicit acknowledgment before merging. An agent does not silently defer; the user decides deferrals.

## Stop-the-line on failures

When `kio-ci test run` or any local CI invocation reports failing buckets, that's a blocker, not a data point.

- Enumerate the failing buckets at the top of the next response — not buried inside a status update or summary block.
- Don't queue more changes in the same area while CI is red; a follow-up commit can mask the regression and make bisection harder.
- Decide from the run's declared purpose. A diagnostic or first-discovery run that is not expected to pass may stay alive after a known failure because the remaining failures are its result. For a correctness or delivery-checkpoint run, determine which needed results a fix would invalidate before deciding to stop. A performance run may remain useful only when the correctness failure does not invalidate the path being measured, and it never earns green-gate credit.
- A changed tree alone does not make a broad rerun necessary. If a reviewed correction is confined to an obsolete test assertion and changes neither production behavior nor other checks' inputs, keep the unaffected checks running and validate the corrected test separately. Record the original failure, the exact test correction and focused result, and why the remaining results still apply; do not relabel the original failed run as passing. A test or harness change that affects other cases requires their relevant coverage again, and changing an expectation never excuses a production defect or an unauthorized contract change.
- If a `kio-ci test run` task fails while other tasks are still running, inspect that task's retained log immediately. Do not sit idle waiting for the final summary when the failing bucket's log is already available. Do not kill the broad gate merely because one task failed: sibling corpus or backend results may be needed for diagnosis, and a nearly complete run may cost less to finish than to replace. There is one important fail-fast case: when an early failure is deterministic and understood, its fix invalidates required broad-run results, an exact-tree broad rerun is unavoidable, and substantial expensive work remains, preserving the diagnostic and freeing those resources is a concrete reason to terminate the red run. Do not complete a stale-tree corpus and then pay for its inevitable replacement merely to follow the default keep-running rule. This judgment applies to actual task failure, not expected `FAIL [...]` output inside a causal self-test whose enclosing task passes.
- Keep the one-command workflow: do not manufacture a duplicate preflight suite that repeats broad-gate work before every `kio-ci test run`. Run the focused checks already required by the change before the broad gate; a Rust change, for example, should not reach the broad gate without its applicable strict Clippy or hygiene coverage. For changed shell scripts, run focused `shellcheck --shell=sh` on those files; `sh -n` checks syntax only and does not substitute. If the fail-fast case above occurs, fix and review the defect, rerun that focused coverage, then launch the replacement broad gate once.
- Continuing to edit while `kio-ci test run` runs is often fine, but do it deliberately: avoid mutating files an in-flight task may still read if you plan to trust that task's result, prefer isolated fixes whose affected bucket already failed or finished, and rerun the necessary focused or broad coverage after the edit. When stopping a run, explain why and identify its worker processes before sending a signal. The launcher's exit alone does not establish that its children have stopped. Check the run's Unix process groups or Windows Jobs and verify that its scheduler leases have drained before reclaiming scratch. Leave other runs alone.
- If failures predate the current session, still surface them ("X failed on the previous run; status now unknown — re-run or investigate?"). The user decides whether to act now, but with the information visible.

Treat unresolved local CI failures as a hard precondition on landing work in the affected area, the same way the [`AGENTS.md`](../../AGENTS.md) § Universal rules "no partial implementations" rule treats half-fixes.

## Verifying the result: don't lose the exit code — or the evidence

### Reporting host languages

When running a gate that exercises host backends, normally tell the maintainer
which host languages are available at least once per session. Use the first
such gate and report any changes on later runs. Base the list on the runner’s
toolchain checks. If availability was checked only for a subset, say which
languages were checked. Mention missing tools and any resulting coverage gaps.

Distinguish the available languages from those selected for the gate. Use the
results to say which backends actually ran, especially when sampling. Keep
compile-only checks distinct from runtime coverage.

### Durable broad runs

Use a persistent session for a long run. Keep the launcher in its
foreground. From the repository root, after deciding the required scope,
add `--keep-logs` or specify a fresh directory with `--keep-logs=DIR`.
The [log guide](../../ci/README.md#keep-run-logs) describes the files.
Capture the entry command's exit status directly. Piping a check through
`tail` or `grep` can discard evidence and return the display tool's status.

Record the revision, inputs, selected tools, options, seeds and log path.
After a disconnect, use the PID and latest starts in `run.log` to find
the original process before launching anything else. Read `exit` and
the per-check logs. An absent status is inconclusive. Check that all
requested work was selected and reported even when the exit status is zero.

### Progress heartbeat: reading a long task while it runs

Use `--scheduler-stats` with `--keep-logs` for resource investigations.
Read the per-check `TIMING` records in the saved log alongside the summary.

The runner updates capable terminals in place every second. Plain
progress appears every five seconds on a terminal and every minute
when redirected. The first updates can show tool preparation
while Cargo builds the compiler or host runners or waits for a permit.
Once dispatch starts, look for the active count and the time since the
last completion. A compiler job can remain active without finishing a check. Inspect the longest
running task, machine load and available space before diagnosing a hang.
`--no-live` defers console results until completion. Use
[focused retries](../../ci/README.md#repeat-failures) on unchanged inputs.
Changing the runner, tool pool or inventory can change a seeded selection.

## Scoping a test pass

Start with `kio-ci test list` or `kio-ci test list repo-lint`. Inspect the
requested paths with `test preview`, then run them with `test run`.
Check the [command reference](../../ci/README.md) for focused workflows.

```sh
ci/target/debug/kio-ci test run repo-lint/version-check
ci/target/debug/kio-ci exec cargo test --locked --manifest-path kio-rs/Cargo.toml --lib
ci/target/debug/kio-ci test run goldens/00_success/exec_hello_world --also-lint --compare-kio-prime --pinned-impls --all-impls
ci/target/debug/kio-ci test run emissions/python/return_path_binder_hygiene --impls=python
ci/target/debug/kio-ci test run generative-tests --gen-count=10 --gen-seed=42 --impls=js
```

A literal path selects that case. A suite path selects a group.
Use `--lint-only` for lint failures. Check each [verifier](../../ci/README.md#run-regular-goldens)
when restricting the host pool. For a custom compiler set `KIO_BIN` to its absolute
path and place `kio-prime` beside it or [select a companion](../../ci/README.md#run-a-host-example)
with `KIO_PRIME_BIN`. `KIO_RUNNER`
can override the runner for one backend. Use `--show-output` for a named
comparison or `--keep-failed` to examine a failed script's private inputs.

### Flags vs. environment

- Select the pool with `--discover-impls`, `--impls=js,rust` or
  `--pinned-impls`. Separately choose `--sample-impls` or `--all-impls`.
  Specify the endpoint policy with `--impl-version`. Check a particular
  generation with [a fixed host](../../ci/README.md#check-a-generation-baseline).
- On groups, use `--sample-cases`, `--sample-cases=N` or `--all-cases`.
  Override a group with `--case-coverage=SUITE:POLICY`. The default local
  run covers ordinary and direct Prime goldens, POC and emissions in
  full, with separate samples for dynamic loading, castles and contributions.
  `--profile=linux-ci` also samples ordinary cases. `--profile=exhaustive`
  requests all cases and both pinned endpoints where applicable.
  [Contributed cases](../../ci/README.md#check-contributed-examples)
  use the upper endpoint. The `kio-prime` suite uses JavaScript to run
  programs. In `goldens`, `--compare-kio-prime` compares the generated
  files for each selected host.
- Keep `--case-seed`, `--impl-seed`, `--gen-seed` and `--gen-count` with
  the checks that consumed them. Run a failed [generated case](../../ci/README.md#run-generated-programs)
  using its printed command. The [formatter check](../../ci/README.md#check-formatter-comments)
  has separate input and replay requirements.
- Use environment variables for resources, paths and child processes.
  Keep workload selection explicit, including when a profile supplies
  defaults. Verify the expanded arguments with `test profile show NAME`.
  A passing single case cannot establish group selection, independent
  checks or scheduling. Exercise the affected layer directly.

### Changing the CI command-line surface updates the instructions with it

Follow [CI development](ci-development.md) for every feature. For changes
to the flags, defaults or coverage of `kio-ci` or its profiles, check these callers and update affected guidance
in the same commit.

- [`AGENTS.md`](../../AGENTS.md) § Universal rules — the local-CI rule, which names the baseline gate every conversation is expected to know before its first action.
- [`TESTING.md`](../../TESTING.md) § Local iteration — the selector-syntax reference the universal rule points at, including § Case coverage.
- **This file** — § Local gate coverage and § Scoping a test pass, which tell an agent which knob scopes by which dimension.
- The affected corpus README, including [`test-data/emissions/README.md`](../../test-data/emissions/README.md) for backend-first sampling and marker semantics.
- [`.github/workflows/ci.yml`](../../.github/workflows/ci.yml), when the change alters what the hosted gate should pass.

Search the full repository for retired flags and script names. Check corpus
guides as well as automation and skills. Follow the
[local guidance audit](../skills/audit-local-running-guidance/SKILL.md)
to compare help and documentation. Verify representative examples in
preview and use a focused execution when preview cannot show the claim.

## Kio-semantic caches

The package-check, typed-module, enriched-IR, emit/artifact, equiv, and Kiodoc snippet caches are keyed by inputs that include the build-time compiler cache identity. That identity folds in the package version, enabled feature set, Cargo manifests, and Rust source files, so a workspace-local compiler edit followed by a rebuild retires stale semantic entries automatically.

Long-lived package cache roots also carry access metadata for `kio cache gc pkg`. A successful cache-using command may run a throttled GC pass for roots it touched; explicit `kio cache gc pkg` runs the sweep immediately. The GC policy is not a CI isolation mechanism.

Corpus checks isolate their inputs and keep shared typed data separate
from script-controlled directories. The warm recheck clears the copied
package cache, then compares process status and both streams across
runs. Custom scripts get an invocation-private typed cache. Check that
it disappears after the case on success and failure. Use `--keep-failed`
when investigating a failed script and remove the retained copy after
inspection.

Use `--no-cache` on `kio` and `kio-prime` for a cold comparison.
The CI round-trip check passes it explicitly to the compiler.

The separate test-runner **artifact** cache keys Rust libraries and executables, Go, Haskell and Swift executables, and Java class archives on their toolchains and compilation inputs. These entries remain available when Kio's own build cache is disabled. Unlike the build caches above, the orchestrators default it to a machine-stable shared root so sibling worktrees reuse compiled binaries; see [`local-tools.md`](local-tools.md) § Compiler cache for the shared location, the size-LRU bound, and the worktree-local override.
