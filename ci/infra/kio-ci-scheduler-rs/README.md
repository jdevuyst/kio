# Kio CI scheduler

This private Rust crate is the one scheduling authority used by Kio's local
and GitHub CI entry points. It schedules work; it does not discover checks or
decide which corpus cases and implementations run.

`kio-ci test run` and `kio-ci exec` use this crate directly. Both resolve
the [shared scheduling directory](../../README.md#scheduling-history)
in the primary worktree. Native test runners link the
same crate, so a Rust compile on a cache miss competes for capacity with a
Cargo build in another worktree. Resource policy, queue state, locking,
held-resource validation and process-tree supervision live here.

## Resources and acquisition order

The scheduler owns three independent resources:

- `work` limits corpus and broad-gate work units. A barrier still consumes one
  work slot, but blocks fresh normal admission until every earlier active unit
  has drained. The launcher’s `--jobs` limits its own worker count. It never
  changes the work capacity claimed here.
- `cargo` is an optional capacity-one serialization resource for top-level
  repository Cargo invocations across sibling worktrees.
- `compiler` covers top-level Cargo, compiler-producing Kio commands, and
  native host compilers. An explicit capacity is a hard ceiling; omission uses
  the conservative policy described below.

The only valid acquisition order is `work -> cargo -> compiler`. Omitting a
resource is valid, so `work -> compiler`, `cargo -> compiler`, and `compiler`
are ordinary paths. `KIO_CI_SCHEDULE_HELD` records a unique canonical subset
in that order. Re-entering a held resource reuses it; trying to acquire an
earlier resource after a later one is an error. A nested barrier cannot
strengthen an already-held normal work lease and therefore reuses that lease.

Compiler claims distinguish ordinary work from a large-native-input precaution.
`CompilerAdmission::acquire_native_for` accepts the complete project-produced
source closure, including the sources behind linked local artifacts and the
driver, excluding the pinned toolchain and standard library. One shared cutoff
of 6 MiB selects the precaution for known totals at or above that size. Smaller
inputs and missing inventories retain ordinary fixed/adaptive admission.
Direct compiler requests retain ordinary admission without an inventory;
the scheduler does not infer input size from program names or parse host dependencies.

At most one independently admitted precaution-class tree is active. Ordinary
work can pass precaution waiters blocked by that tree, subject to aggregate
capacity. Once it drains, the oldest pending precaution claim regains its FIFO
priority. A waiting claim consumes no active permit. Source volume is an
empirical admission precaution, not a memory estimate or proof that smaller or
unmeasured inputs are inexpensive. Missing inventories receive no extra
memory-overlap protection.

Nested commands retain their root's class and lease. Whole Cargo invocations
and mixed compile/execution commands such as `go run`, `go test`, `go tool dist`
and interactive GHC stay ordinary; their descendants are outside the additional
native-tree bound. This policy does not count individual compiler processes,
limit compiler-internal fan-out or guarantee against memory exhaustion.

A top-level Cargo invocation automatically shares the `cargo` permit
with retained builds when the machine has at most 8 GiB of memory.
A child that already holds compiler capacity continues under its parent.
With more or unknown memory, `KIO_CI_SERIALIZE_CARGO=1` opts into
serialization across this repository and its sibling worktrees. Cargo invoked inside emitted projects or fixture
crates remains direct so it cannot recursively acquire repository resources.

`KIO_CI_SCHEDULE=DISABLE` explicitly bypasses resource admission. Process-tree
supervision remains active; bypassing admission does not bypass cancellation
or timeout ownership.

## State and crash consistency

Each resource uses the same layout below `KIO_CI_SCHEDULE_DIR`:

```text
<resource>/
  state.lock
  claims/
    <immutable-id>.lease
    <immutable-id>.pending | <immutable-id>.active
```

The immutable identifier encodes protocol version, live-queue ticket, claim
kind, and requested capacity. The locked lease is deliberately zero length;
state is represented by separate markers. This avoids reading, truncating, or
renaming a file while another process has it locked, operations whose sharing
semantics differ on Windows. Activation creates `active` before removing
`pending`; if both appear after an interruption, `active` wins. Scanners hold
`state.lock`, prove liveness only with a non-blocking lease-lock attempt, close
an unlocked lease before removing its files, and remove orphan markers. An
unknown live protocol record fails admission closed. Queue tickets derive from
live claims, so there is no truncate-and-rewrite counter that can poison later
admission after a crash; an empty queue may safely restart at ticket one.

All active clients use the same protocol and shared state root. Separate
concurrent state layouts would permit oversubscription.
When changing claim formats, drain all clients and rebuild both the scheduler
and linked runners before admitting new work. Unknown live claims fail closed;
that safeguard is not a rolling-upgrade protocol. Do not clear live state to
make incompatible clients proceed.

## Process-tree lifetime

Admission belongs to the complete launched process tree, not just its leader.

On Unix, an admitted child inherits the locked lease's open file description.
`KIO_CI_SCHEDULE_LEASE_FDS` is a strict inventory of those private descriptors;
values must be unique canonical integers above the standard descriptors. A
short-lived leader may exit without freeing capacity while any descendant
still owns a copy. The Unix invocation waits for and returns the leader's exit
status; it does not wait for every descendant, but later admission remains
blocked until the last inherited lease descriptor closes. Catchable supervisor
signals are forwarded to the child; even an uncatchable supervisor death cannot
make a surviving descendant's lease appear stale. A genuinely closed caller
stdin remains closed for the Unix child.

On Windows, the scheduler creates the child suspended, creates an unnamed Job
Object with kill-on-close, assigns the child before any user code runs, resumes
its primary thread, preserves the leader's exit status, and then waits for the
Job's authoritative active-process count to reach zero. Assignment or resume
failure kills and reaps the suspended child. If the supervisor dies, closing
its last Job handle terminates the tree before the permit can be reused.
Windows 8 or newer supports compatible nested Jobs; a host Job with
incompatible restrictions makes assignment fail closed rather than allowing
an unsupervised launch. When the caller's stdin was closed, the Windows adapter
uses `NUL` so the child observes EOF without receiving an invalid native
handle. The adapter owns the admitted command's entire Windows creation-flags
field and sets `CREATE_SUSPENDED`; callers of this internal API must not depend
on preserving preconfigured creation flags.

The Kio Job permits explicit breakaway because the readiness hook described
below must not trap a daemon in an enclosing Kio resource. Ordinary admitted
commands never request breakaway, but a command that deliberately creates a
child with `CREATE_BREAKAWAY_FROM_JOB` can escape. This scheduler is cooperative
resource control, not a security sandbox. An outer host Job may still reject
breakaway; escaping Kio's own nested Jobs is the invariant needed for correct
draining.

## Generic readiness hook

The optional post-admission hook is a tool-neutral command vector: one program
plus zero or more prefix arguments. The scheduler appends
`--compiler-readiness -- <target> <target-args...>`, runs it after a compiler
queue wait and before target lease inheritance or Job creation, and refuses to
launch the target if the hook fails. Library callers receive the same vector
through the strictly counted private environment variables
`KIO_CI_SCHEDULE_READINESS_HOOK_PROGRAM`,
`KIO_CI_SCHEDULE_READINESS_HOOK_ARG_COUNT`, and
`KIO_CI_SCHEDULE_READINESS_HOOK_ARG_<N>`.

That probe belongs to a newly acquired compiler lease. A nested compiler
command carrying the canonical inherited `compiler` marker reuses both that
lease and its already-established readiness instead of spawning another probe;
an independent later acquisition probes again. No result is persisted between
leases, and malformed inherited markers fail closed rather than granting reuse.

The hook cannot retain Kio resources. On Unix its child closes every descriptor
in the validated lease inventory before `exec` and receives neither the
inventory nor `KIO_CI_SCHEDULE_HELD`. On Windows it alone is launched with
breakaway semantics and waits only for the hook leader, allowing a daemon it
starts to outlive the hook without pinning a Kio Job.

The caller knows which tools can start a daemon. The
[shared sccache adapter](../kio-test-runner-rs/src/shared/sccache.rs)
prepares `sccache --dist-status` for `kio-ci exec` and Rust runner cache
misses. The scheduler runs the supplied probe in isolation after admission.
An explicit library hook takes responsibility for the probe when configured.
Keep executable recognition and tool-specific arguments in the caller.

## Omitted compiler capacity

Omitted capacity uses best-effort aggregate feedback. One bounded transient
`compiler/feedback-v1` record shares its target and sample cadence under the
existing claim-store lock. Only the valid FIFO head advances it. Clients
honor the minimum live adaptive CPU ceiling, shared target, and explicit fixed
capacity. Fixed-only activity bypasses feedback.

A lone compiler request always gets one slot without probing the host. If
another request arrives before the current one-second observation expires,
it can reuse the previous target when the observed memory headroom is at
least 20%, pressure is clear, and the live ceiling matches the sampled CPU
count. Lone requests never extend that deadline. After a longer gap or a
ceiling change, demand starts again at one.

The target starts at one. Comparable native CPU/memory samples, queued demand,
and spare capacity permit paced additive growth. Allow one extra producer
after one second if at most half of CPU capacity was busy, at least 40%
of memory was available at both readings, availability fell by at most
five percentage points and pressure stayed clear. Otherwise wait at least
two seconds between increases. Low available memory or an
available pressure signal resets the target to one, stopping additional
admission while a compiler lease remains active. Healthy observations resume
paced growth under the headroom and timing conditions, including while earlier
commands remain active. Missing, stale, malformed, or unwritable state and
unavailable comparable observations fall back to one. Samples, including
unavailable results, are throttled; idle commands do not invoke native probes.
The CPU ceiling comes from
`std::thread::available_parallelism`. Whole-host utilization cannot establish
spare capacity inside a smaller reported CPU domain, so a scope mismatch uses
the fallback rather than extrapolating.

Linux reads bounded aggregate CPU and memory counters. For each visible
[cgroup v2](https://docs.kernel.org/admin-guide/cgroup-v2.html#memory)
limit it subtracts that group's current usage, including siblings at
parent levels, then takes the least available memory. The walk stops at
the mounted root. Invalid paths and paths deeper than 32 levels fall
back to one compiler. Memory pressure readings, where available, apply
both system-wide and within each group. A pressure reading alone cannot
identify a failed worker.

macOS uses native CPU counters, physical memory size and
the kernel's available-memory percentage (`kern.memorystatus_level`) and
its pressure signal (`kern.memorystatus_vm_pressure_level`). Only normal
pressure permits growth. A missing reading limits admission to one compiler.
Windows uses native CPU, physical-memory and commit-headroom counters. Its group-limited CPU API
falls back above one processor group. These observations are not complete
accounting of hidden resource domains or future allocation bursts. Even one
arbitrary compiler command can exhaust memory; this policy makes no universal
OOM guarantee.

`--scheduler-compiler-jobs=<N>` sets a shared limit once. The CLI can
inspect or replace it with `scheduler status` or `scheduler set`.
A numeric setting replaces the adaptive target. The smallest active or
pending producer cap still applies. Automatic mode restores feedback.
Admission changes never suspend or terminate running commands.

Test runs hold shared locks on `compiler/runs.lock` through preparation
and execution. The compiler state lock serializes joins, edits and
admission. A scan discards `limit-v1` if no run or request is alive, even
after a crash. The revision changes on each actual edit so a run can
detect a brief change back to its original setting between observations.

## Compiler-admission trace

Set `KIO_DEBUG_CI_SCHEDULER_TRACE=<run-token>` to record the compiler
admission decisions made by independent claims. The token is a portable path
component: 1–64 ASCII letters, digits, `-`, or `_`, excluding reserved
portable filenames. Each acquisition creates a unique
`<KIO_CI_SCHEDULE_DIR>/debug/compiler-admission/<run-token>/<pid>-<sequence>.jsonl`
file with `create_new`; repeated queue tickets therefore cannot overwrite an
earlier acquisition. Disabled scheduling and inherited compiler-lease reuse do
not create a new file.

Every line uses schema `kio-ci-compiler-admission-v6`. It carries one wall-clock
anchor plus monotonic elapsed time, process and acquisition identity, queue and
capacity state, the fixed/adaptive mode, the decision, and its typed blockers.
The `class`, `active_native` and `oldest_eligible_ticket` fields distinguish
large-input precaution contention from aggregate capacity and queue order;
`native-tree-active` identifies a precaution claim blocked by an active one.
`classification_reason` distinguishes ordinary work, small input, large input,
and unknown input. `native_input_bytes` is null without a complete inventory;
complete totals saturate at `u64::MAX` rather than overflow into a smaller class.
`native_input_precaution_bytes` records the shared cutoff. None of these values
enters artifact cache keys or persisted learned state.
An adaptive claim stopped at its effective bound records
`adaptive-cap`; a smaller explicit request records `fixed-cap`. Evaluations
that do not consult feedback carry a null `adaptive_capacity`; non-head
adaptive evaluations also carry a null `effective_limit`. Repeated
waits are emitted only when their semantic queue state or blocker changes.

Trace files persist until explicitly removed; the scheduler does not rotate or
garbage-collect them. With the default state discovery, find a token's files at
`scheduler/debug/compiler-admission/<run-token>/` under the primary
worktree's [machine directory](../../README.md#scheduling-history).
After every process in that traced run has exited, remove that token directory
when its evidence is no longer needed. A trace setup or write failure fails the
affected acquisition as a compiler-admission error rather than silently leaving
an incomplete diagnostic record.

The target is attributed only by the hex-encoded bytes of its generic program
basename. The scheduler never classifies that basename or recognizes a
compiler, wrapper, backend, or cache tool by name. The trace records admission
decisions, not a synthetic release event: process-tree lease lifetime remains
authoritative. Trace directory creation starts only after queue-ticket
publication, and all trace setup and writes occur outside `state.lock`.
Enabling the probe does not change admission policy.

## Bootstrap, self-test, and platform evidence

Follow [the setup instructions](../../../INSTALL.md) to build `kio-ci`,
including the scheduler. The bootstrap scripts invoke Cargo directly for
that first build.

Run `kio-ci test run scheduler-self-test scheduler-tests` to exercise both
checks. The self-test uses isolated state, takes each kind of permit and
supervises a child that prints the test command's help. The second check
runs this crate's tests. The macOS and Windows profiles select both checks.
The Windows-only
`scheduler_job_nests_inside_an_outer_job` test creates a real outer Job before
exercising the scheduler's inner Job. Cross-target checks remain useful compile
evidence, but cannot prove advisory-lock semantics, inherited Unix descriptors,
suspended Windows spawn/assignment, nested Jobs, breakaway, or complete Job
draining.

See [`TESTING.md` § Local iteration](../../../TESTING.md#local-iteration) for
operator-facing concurrency controls and [`INSTALL.md` § Build and check](../../../INSTALL.md#build-and-check)
for compiler-cache setup.
