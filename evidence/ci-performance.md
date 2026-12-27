# CI performance evidence

Measurement and acceptance records for test infrastructure, resource scheduling
and CI build preparation. Kio compiler and language-tooling measurements are in
[compiler performance evidence](compiler-performance.md).

Historical records do not automatically revalidate the current implementation.
Each record preserves its available workload, controls, source/test anchors,
settings, results and claim limits. Some inherited summaries do not identify the
measurement's source commit, exact toolchain, full invocation or raw-log
location. An omitted identifier or setting remains unrecorded; it must not be
inferred from the current checkout. Claims apply to the stated experiment and
assumptions, not to an unspecified current toolchain or whole-gate comparison.
Links to retired shell scripts show the versions shipped with Kio 0.3.5.
Individual measurements may refer to earlier revisions.

## Scheduling mixed compiler cases

Two debug builds of `kio-ci` ran the same checkout with the same
prebuilt corpus compiler on ARM64 macOS. The earlier runner was built
from `a506b0fc8`. The candidate measured embedded scripts, prioritized
longer jobs and used the revised CPU and memory feedback. Both used
local history and automatic concurrency. The workload was
`test run golden-compile --sample-cases=100 --case-seed=4293`. After
warming history, the order was earlier, candidate, candidate, earlier,
earlier, candidate. Each run passed the same 78 checks and reported the
same 22 exclusions for cases requiring host scripts.

| Runner | Check durations in seconds | Sampled peak aggregate RSS in MiB |
| --- | --- | --- |
| Earlier | 18.15, 16.88, 16.98 | 691, 696, 690 |
| Candidate | 16.18, 16.44, 16.46 | 622, 619, 587 |

The median fell from 16.98 to 16.44 seconds. In the first run with
corrected timing keys, four long scripts started after 13 seconds.
After two observations, all four started within half a second.
The memory figures sum resident sizes in the process tree and may
count shared pages multiple times. The comparison measures the
combined changes on this selection. It cannot isolate the effect of
one heuristic or predict the duration of an entire gate.

## Optimized compiler test builds

In an ARM64 macOS `hygiene/kio-rs` run with automatic scheduling, the
two largest individual Rust compiler footprints were 6,466 and 3,724
MiB. They were observed separately. The sum estimates the demand if
their peaks coincide. Resident size alone missed compressed pages.
Reserve about 10 GiB for this pair when choosing Cargo parallelism
for the optimized test build. The check reached the integration tests
and exposed a separate failure in virtual project validation. These
memory observations establish neither a passing check nor a time saving.

## Runner cache fingerprints

A Java class cache hit still reads and hashes the JDK module image.
On ARM64 macOS with Rust 1.100.1 and Temurin 21.0.13.1, the image
was 140,960,758 bytes. Compare the runner manifest's dev setting
with the same build at opt-level 0 for `blake3`. Build from the same
checkout and retain the binary from each command before the next build.

```sh
runner=ci/target/debug/kio-ci
manifest=ci/infra/kio-test-runner-rs/Cargo.toml
"$runner" exec cargo build --manifest-path "$manifest" --locked \
  --no-default-features --features java --bin kio-test-runner-java \
  --config profile.dev.package.blake3.opt-level=0
"$runner" exec cargo build --manifest-path "$manifest" --locked \
  --no-default-features --features java --bin kio-test-runner-java
```

In a fresh copy of `test-data/goldens/00_success/exec_hello_world/workdir`,
run `kio build java` once. Use one empty `KIO_TEST_RUNNER_BUILD_CACHE_DIR`
and one `KIO_DEBUG_TEST_RUNNER_COMPILER_OBSERVER` that records each
compiler invocation and executes the original command. Give both
runners `--package-name hello --protocol testapi-print out/java`.
Verify every exit status and stdout against the golden.

Warm both profiles twice, starting with the control. Then repeat
the order 0, 2, 2, 0 four times. The median of eight complete runner
invocations per profile fell from 2,137 ms to 244 ms. The observer
saw a single `javac` invocation during the first warmup. Both builds
therefore reused the same class archive. These times include JDK
identification, archive extraction and running Java. They exclude
building the runner and generating Java. The same hashing dependency
also serves the Rust, Go, Swift and Haskell caches. The timing result
applies only to this Java workload.

## Java compiler memory

On ARM64 macOS with Temurin 21.0.13.1, generate 250 programs with
`kio-gen` seed 192. Build the Java targets of `prog_000097` and
`prog_000227`. For each program, compile the sorted Java sources in
`out/java/prog/` to a fresh directory with `javac -d DIR`. Compare
the default invocation (A) with `javac -J-XX:+UseSerialGC -d DIR` (B).
Run ABBA twice, recording elapsed time and maximum resident set size
with `/usr/bin/time -l`. Compare the relative paths and SHA-256 hashes of
every class after each compile.

| Source bytes | Classes | Median peak MiB, A / B | Median seconds, A / B |
| ---: | ---: | ---: | ---: |
| 90,605 | 65 | 132.8 / 114.7 | 0.845 / 0.870 |
| 352,002 | 135 | 135.6 / 120.9 | 1.135 / 0.925 |

All 16 compilations produced matching classes for their inputs.
The measured benefit was lower peak memory for these two compiler
workloads. The elapsed times varied. These measurements exclude
the runner's driver and program execution.

## Checking the pinned manager in a development build

With Rust 1.100.1 on ARM64 macOS, build the native CI launcher once
with the default development settings and once with only `sha2` at
optimization level 3. For each build, run `kio-ci toolchain bootstrap`
into a disposable store with a local copy of mise 2026.10.11 as the
download. Exclude the first run. Time four further invocations using
that store. Each invocation reads the same 129,960,800-byte executable,
checks its digest and queries its version.

| Build | Warm wall times in seconds |
| --- | --- |
| Default | 1.262, 1.246, 1.246, 1.255 |
| Optimized SHA-256 | 0.107, 0.085, 0.085, 0.085 |

Keep the development override local to this dependency. These timings
cover an existing manager, excluding compilation and network access.

## Hashing rendered packages

The corpus compilers hash rendered Kio′ modules when constructing artifact
keys. The named-import loader comparison used the 0.3.4 input to
`exec_dyn_load_named_import_records`, changing only the macro projection
keyword and retaining source offsets. A layout change increased the
rendered size from 19.2 MB to 55.9 MB. Haskell target dispatch rose from
8.33 s to 8.80 s on average, with most of the difference outside the emitter.

A probe called `ArtifactInputFingerprint::from_parts` on the rendered files
with representative module headers. The same bytes gave identical digests
with both profiles. Each mean covers two sets of five hashes following a
warm-up, reversing the input order between sets.

| Input | Default dev BLAKE3 | BLAKE3 at opt-level 2 |
| --- | ---: | ---: |
| Earlier layout | 240 ms | 12 ms |
| Revised layout | 712 ms | 33 ms |

For a whole-command comparison, both full snapshots used the
[revised renderer](compiler-performance.md#rendering-large-prime-modules),
Rust 1.100.1 on arm64 macOS, dev opt-level 2 for `kio-lang`, debug assertions
and overflow checks. Only the `blake3` override differed. The test ran
`kio build haskell` in fresh package directories with the same inputs,
using the default dependency setting first and last. It took 25.77 and
25.48 s with the default, 24.24 and 23.32 s with the override. All 38 Haskell
files and a separate emission of 24 Kio′ files matched byte for byte.
The fingerprint probe isolates one hashing cost. The command exercises
other hashes too.

In a separate release comparison the loader test followed by its Haskell
build averaged 42.31 s on 0.3.4 and 40.85 s with both optimizations.
The same loader sources were used with the keyword adjustment above.
The order was revised, release, release, revised. This comparison
excludes changes to the loader fixture itself.

Changing the profile rebuilt BLAKE3 and the full compiler in 7 min 38 s
with one Cargo build job. Rebuilding the compiler for the renderer edit had
taken 7 min 29 s. These are preparation costs for distinct edits. Neither
isolates the incremental cost of optimizing BLAKE3. The command timings
exclude preparation and apply to the full compiler. The reduced compiler
uses the same cache keys and profile controls.

The shared build helper restricts the override to the two compiler keys.
The schedule entry, LSP snapshot, emission sampling and host documentation
self-tests rejected the missing argument and passed with it. The verifier
and ordinary test controls retain their own profiles.

## Compiler admission on macOS

On macOS, counting only free pages held the adaptive compiler limit at one
for all 798 observations in a warm golden run. The scheduler now uses the
kernel's available memory percentage and pressure level. The comparison
changed the scheduler alone, with eight logical CPUs and 8 GiB of memory.
No run set a fixed worker or compiler limit.

| Memory signal | Elapsed seconds | User plus system CPU seconds |
| --- | ---: | ---: |
| Free pages | 242.02 | 695.79 |
| Available percentage and pressure, first run | 183.81 | 849.66 |
| Available percentage and pressure, repeat | 181.13 | 852.80 |

The higher concurrency cut elapsed time by about a quarter and consumed
more CPU time. Memory pressure remained normal at 20-second intervals.
The swap-out counter did not increase. One control run and two runs of
the revised policy establish a result for this workload only.

The test used the 0.3.4 golden case layout with the updated compiler and
compatible source spellings. From 1,835 regular cases the sample covered
all 19 categories, with 88 successes including four dynamic loaders and 40
other cases. Cases were ranked within each group by SHA-256 of the UTF-8
string `1797135991:<case-name>`. The launcher used case seed `1797135991`,
implementation seed `1270882427` and
`--all-impls --sample-impls --impl-version=sample`. The eight host languages
contributed 21 distinct backend, generation baseline and toolchain combinations.
All three runs matched on actual assignments, 128 regular executions, 36
direct Kio′ executions, 46 dynamic Kio′ executions and their 210 invariant
and 210 warning checks. No Cargo target needed rebuilding.

## Compiler demand after short idle periods

A warm corpus worker spent most of six seconds waiting to start four short
compiler commands. Eight test workers remained active when a momentary gap
in compiler requests reset the admission limit from six to one. The last
memory observation was 587 ms old and showed spare capacity. The following
comparison tested reusing the latest observation across such a gap.

At `fa10061cce`, the comparison covered the 251 regular goldens from
`00_success/exec_dyn_load_loop_reentry` through
`00_success/exec_match_per_factor_decomp`, inclusive. The compiler, runners,
backend assignments and warm native caches were held constant. Each run
passed all 251 executions, invariant checks and warning checks, including
the same Java compiler invocation. Eight logical CPUs were available.

| Compiler admission policy | Elapsed seconds | User plus system CPU seconds |
| --- | --- | --- |
| Reset after every gap | 254.13, 266.19 | 1578.44, 1704.60 |
| Reuse within the original sampling interval | 251.46, 243.77 | 1667.30, 1627.44 |

The order was baseline, candidate, candidate, baseline. At one-second
intervals when at least six workers were active, queued compilers saw a
limit of one or two in 34 and 30 baseline observations, compared with 15
and 14 candidate observations. The runs recorded no memory pressure.
These results cover the selected corpus range.

After adding the CPU-ceiling check and protecting the idle qualifier against
a partial write, a further baseline run took 265.53 seconds and the final
implementation took 247.68 seconds. They used 1700.50 and 1671.23 CPU seconds
respectively and passed the same checks.

With Linux process affinity restricted to two CPUs, the two baseline runs
of 508 direct Kio′ goldens took 101.53 and 99.36 seconds. Two runs of the
intermediate implementation took 103.51 and 100.45 seconds. The final
implementation took 103.81 seconds. Each also passed all 508 invariant
checks and all 508 warning checks. These runs show no speedup in the smaller
CPU domain. Simulated pressure, a changed ceiling and the expiry boundary
are exercised separately by the scheduler's deterministic tests.

## Compiler admission for short corpus jobs

The direct Kio′ suite starts many short-lived compiler processes. A trace of
508 cases recorded 1,743 compiler requests. With a fixed 50 ms retry, 1,459
requests observed an empty set of active compilers on at least one wait. A
queued request still has to wait for its turn in FIFO order. Retrying after
5 ms and doubling the interval to a ceiling of 50 ms lets the queue advance
sooner when its head is ready. Longer waits retain the existing cadence.

The comparisons used the same compiler, corpus, native runners and case
assignments at `fafad041cc`. Only the scheduler executable changed. Runs
alternated in baseline, candidate, candidate, baseline order. Each direct
run passed 508 case verdicts, 508 invariant checks and 508 warning checks.

| Workload | Fixed retries, elapsed seconds | Increasing retries, elapsed seconds |
| --- | ---: | ---: |
| Direct Kio′ goldens, eight logical CPUs | 59.02, 59.89 | 57.11, 52.93 |
| 56 ordinary goldens across eight backends | 62.83, 64.10 | 64.44, 62.64 |
| Direct Kio′ goldens restricted to two CPUs | 103.53, 107.57 | 105.60, 100.84 |

The eight-CPU direct runs were faster in both comparisons. The ordinary and
two-CPU times overlapped. All ordinary runs reused warm native artifacts.
The two-CPU comparison restricted process affinity on the same Linux host.
In a separate trace the sum of acquisition times fell from 204 to 175
seconds across concurrent requests. Median acquisition rose from 101 to
126 ms, so individual requests did not uniformly improve.

## Authored warning checks for castles

The sampled castle receipts at `3722e6451e` and `24f7cfecab` selected the same
ten case, backend, and baseline combinations. Both recorded 101 case-binary
verdicts and no Cargo compilation starts. The later receipt also recorded
101 warning verdicts. The castle group's CPU time rose from 292.03 to 833.84
seconds. The later verifier needs a report for each authored workdir.
Sampled-out castles have no implementation reports, and selected castles
compile from baseline copies whose reports identify the copy. The group
timings do not isolate the cost of the new checks.

A Linux probe used the full `24f7cfecab` corpus compiler with package opt-level
2, Rust 1.99.0, and exact tracked castle inputs. Both arms ran the warning
verifier. The probe launched each arm twice in opposite orders, with separate
empty caches and no Cargo preparation. For selected `diff3_merge_audit` the
probe prepared a Swift 6.3 baseline copy, ran `kio test` and `kio build swift`,
then checked the authored workdir. The cache-enabled arm reused typed modules
already validated during the baseline run. The totals include the compiler
and verifier descendants and omit native execution and scheduler admission.

| Workload | Uncached fallback CPU | Cache-enabled fallback CPU |
|---|---:|---:|
| Sampled-out `inventory_cycle_counter` without a prior compiler invocation | 2.67–2.84 s | 2.81–3.10 s |
| Selected `diff3_merge_audit` authored check | 5.95–6.33 s | 1.04–1.07 s |
| `diff3_merge_audit` baseline preparation, Kio test, build and authored check | 12.79–13.15 s | 7.90–8.13 s |

Both routes produced the same package, source diagnostic keys and operational
warning set. A separate cache-hit probe introduced an unused binding in each
authored workdir. The stale clean result was rejected, and both cold checks
and renewed cache hits reported the same `LocalBinding` key and exit 90.
The first change used cache-enabled fallbacks for a selected castle's authored
workdir when it had no explicit warning expectations. The auxiliary-root
and missing-report controls live in
`ci/checks/repo-lint/kio-prime-roundtrip-batching-selftest.sh`.

The before/after harness pair ran the normal Swift runner for
`diff3_merge_audit` on Swift 6.3.3 and kept `inventory_cycle_counter` in the
same pass with case-binary checks only. The native output, toolchain identity,
verdicts, and full-compiler warning reports matched after normalizing root
paths and the intended fallback flag change. The selected fallback went
from 5.83 to 0.97 compiler CPU seconds, with 26 typed cache hits after the
change. The sampled-out fallback kept `--no-cache`. The two-case harness,
including native execution and scheduler admission, used 37.32 then 32.55
CPU seconds and 23.15 then 20.16 wall seconds. This single native pair
corroborates the scoped compiler probe.

### Typed-cache reuse among sampled-out castles

A follow-up used the full `6761289a54` corpus compiler at the same Rust and
profile settings. Both arms checked the exact authored sources from
`array_log_compactor`, `inventory_cycle_counter`, `petri_net_reachability`,
and `turtle_ascii_plotter` in that order. All four were sampled out of native
execution in the seeded run. Each arm ran twice in alternating order.
The cache-enabled arm started each sequence with an empty shared typed cache.
Each check generated its strict, authored-root warning report. Detailed
frontend timing was disabled and typed-cache event logging was enabled.

| Four-case sequence | Wall | CPU |
|---|---:|---:|
| Uncached authored checks | 13.020–13.414 s | 26.653–28.245 s |
| Run-shared typed cache | 12.393–12.559 s | 23.255–23.594 s |

Totals include compiler execution, report comparison, cache population and
cleanup. The first check wrote 21 entries with zero hits. The second and
fourth recorded 13 and 12 hits, respectively. The third has no cache directive
and logged no cache activity. The shared store occupied 1,291,367 bytes.
Each report matched its counterpart after removing the command arguments.
In a separate warmed root, introducing an unused binding produced exit 90
and the same `LocalBinding` warning with either cache setting. Restoring the
source restored success and the original report. These results cover a
serial compiler sequence with four cases. Full gate savings are unmeasured.

A separate before/after `ci/run-tests.sh` invocation narrowed to those four
cases and selected a different case for native execution. Both arms logged
four invariant passes, four strict authored warning passes and zero runner
executions. The fallback arguments changed from `--no-cache check` to
`check`. The same two packages recorded 13 and 12 hits, and the package
without an explicit cache continued to log no cache events. Reports matched
after removing the invocation arguments. The harness comparison checked
dispatch and diagnostics while other build work was active.

## Authored warning checks for sampled-out dynamic goldens

After a successful regular phase, the golden orchestrator preserves the
authored workdir cache for declarative `run.args` cases that are sampled out
of dynamic execution and have no explicit warning expectations. The dynamic
unit still runs the source invariants and produces a warning report for the
authored package through the compiler's ordinary `check` path. The compiler
validates its own cache against the selected pipeline and parsed source
bytes. The normal cold execution path still applies to selected and custom
cases. Auxiliary roots and cases with explicit warning expectations retain
their uncached fallback.

A four-case Linux probe used the full `654ed25457` compiler, Rust 1.99.0 and
the corpus compiler's package opt-level 2. In each sequence, real `kio test`
commands populated the authored caches of all four packages. Regular native
baseline variants can compile a private copy, so this probe begins with
explicitly populated authored caches. Two sequences per arm ran in opposite
orders. The control cleared the existing
package caches and used `--no-cache`; the other arm preserved them. Both
arms checked the same authored source and compared its report with the
production warning verifier. Warm typed-module data from the producer used
a different run root, as it does across ordinary phase invocations.

| Four-case warning fallback | Wall | Process CPU | Package-check hits |
| --- | ---: | ---: | ---: |
| Clear and check without cache | 10.684–11.467 s | 26.840–27.244 s | 0 per sequence |
| Preserve authored cache | 0.727–0.764 s | 2.780–2.889 s | 3 per sequence |

All 16 successful checks matched report content after removing the invocation
arguments. `exec_block_thunk_nullary_signature`, which has no cache directive,
reanalyzed on every check. Appending a private unused declaration to the
rerooted `dict/dict.kio` in a warmed `exec_dict_fold_list_interop` package
invalidated the package hit and produced exit 90 and the expected source
warning. Restoring those bytes restored a clean result. The sample measures
only the fallback compiler processes after the common producers.

A separate production `ci/run-tests.sh` replay of
`exec_ease_widen_and_project` started both arms with a real authored
`kio test`. Both dynamic arms verified the authored warning result and
executed zero implementations. The control cleared the package cache.
The opted-in arm retained its exact cache bytes across dependency
materialization and the warning check. The progress self-test pins this
dispatch and the cold routes for selected, explicit-warning, custom and
direct dynamic checks, as well as uncached auxiliary roots.

### Populate the authored cache during regular validation

The regular phase of the golden orchestrator can populate the main authored
workdir through its warning fallback when the fixture is declarative and has
a regular implementation. Regular
units still clear the package cache before their checks. Their baseline build
can populate the run's typed module store even when it runs in a private
copy. The authored fallback still checks the original sources and produces a
fresh report. The later checks-only dynamic phase can reuse that complete
package result after validating its key. Explicit warning expectations,
custom and known-failing fixtures, auxiliary roots and independent cold
checks retain their own paths.

A Linux comparison ran the ordinary Python 3.10 baseline and source checks
for `exec_dict_fold_list_interop`, followed by its sampled-out dynamic unit.
The two policy arms used the same compiler, native runner, source inputs,
warning verifier and selected checks. The measured accounting instrumented
compiler and runner invocations. Each policy ran twice in alternating order.

| Regular plus dynamic | Wall | Process CPU |
| --- | ---: | ---: |
| Uncached regular fallback | 26.27–27.26 s | 65.94 s |
| Cache-enabled regular fallback | 19.21–19.45 s | 43.18–43.39 s |

Regular fallback CPU fell from 12.35–12.39 s to 1.58–1.64 s. The first
cache-enabled authored check missed the whole-package entry and reused
validated typed entries for 51 modules. It wrote one package proof. The
following dynamic checks forced zero modules and took 0.27–0.32 CPU seconds,
compared with 51 forced modules and 12.55–12.99 seconds after the uncached
regular fallback. All eight authored report payloads matched after removing
the invocation arguments. The ordinary Python host process used less than
0.1 CPU seconds per run. Independent replay of the captured reports used
0.02–0.03 seconds wall without a compiler invocation.

A cold check and subsequent hits on two builds of identical compiler sources
produced the same authored reports and retained the proof bytes. Separate
changes to the authored module and to a materialized dependency each caused
a miss and exit 90, reproduced the uncached warning on a renewed hit, and
returned to a clean report after restoration. The progress self-test also
pins the regular cold clear, eligible fallback command, and the paths for
explicit warnings, auxiliary roots and custom cases. This paired comparison
measures one package.

The first rollout populated this cache for fixtures eligible for the later
dynamic phase. Matched warm `SAMPLE_IMPL` runs at `bb29e4840f` and
`3028de5f9d` used Linux, Rust 1.99.0, the same three replay seeds, eight
work slots and adaptive compiler admission. Both runs passed 92 tasks and
matched all 3,003 golden plans and 2,376 actual baseline executions. All
10,477 inventoried golden native cache entries remained unchanged, with no
new publications. Profile preparation was outside timing and took 1,213
and 1,108 seconds, respectively.

| Warm gate metric | Before | Cache population |
| --- | ---: | ---: |
| Inner gate wall | 2,018 s | 1,821 s |
| Golden-group process CPU | 8,811.4 s | 7,558.6 s |
| Observed regular worker span | 1,396.9 s | 1,212.5 s |
| Observed dynamic worker span | 140.5 s | 87.6 s |

Worker spans include admission and overlap. The paired package probe above
measures the cache mechanism directly. The later gate ran 241 seconds longer
than the historical 0.3.1 acceptance reference, which differs in toolchain,
warning policy, and 82 actual baseline executions.

The same regular reuse applies when a fixture has no dynamic marker. The
Java 21 `exec_insertion_sort` and standalone JS
`ffi_host_substituted_unit_callback` goldens both run through ordinary native
baseline copies. An opt-level 2 Linux probe used identical sources, fixture
checks, host runners and warning verification with each fallback policy.
The Java arms started with separate empty runner caches, then repeated in
reverse order with their respective artifacts retained. Both cold arms
launched one `javac`; both warm arms retained the prior class archive and
launched none.

| Regular Java check and runtime | Wall | Process CPU |
| --- | ---: | ---: |
| Cold host cache, uncached authored fallback | 12.20 s | 21.30 s |
| Cold host cache, cache-enabled authored fallback | 9.87 s | 17.32 s |
| Warm host cache, uncached authored fallback | 10.70 s | 17.06 s |
| Warm host cache, cache-enabled authored fallback | 8.95 s | 13.93 s |

Each Java authored check missed the whole-package result. The enabled arm
reused all 21 validated typed modules and wrote one checked package entry.
It used 0.45–0.46 CPU seconds versus 3.68–3.76 seconds for the uncached
check, growing the local cache tree to 1,424 bytes. The two-module JS control
used 9–11 CPU milliseconds across all four alternating arms and grew the
cache tree to 1,527 bytes in the enabled arms. Its result illustrates the
small write and storage cost when little compiler work can be recovered.
Runtime, invariant and authored warning verdicts passed in all arms. The
authored warning payloads matched after removing invocation arguments.
These are per-fixture measurements.

A separate run of the production regular route added one unused private
declaration after the baseline copy had built and run, first in the authored
module and then in a materialized dependency. The authored fallback recorded
one and two typed misses respectively, and each strict warning verdict
failed with the same diagnostic as an independent uncached check. The
ordinary Java runtime and source invariants passed throughout. Restoring
the bytes restored both the clean warning report and all 21 typed hits.

The regular fallback also reuses validated results from `run.test-only`
builds. In an alternating Linux opt-level 2 panel,
`build_match_arm_condition` used 3.36–3.51 CPU seconds for the uncached
authored check and 0.44–0.45 CPU seconds with reuse. Whole-unit CPU
changed from 14.91–14.97 to 12.21–12.36 seconds. The check reused 14
typed modules and wrote a 1,460-byte package cache tree.
`test_equiv_literal_reflexive` used 9–11 CPU milliseconds per authored
check and wrote a 1,337-byte tree in the enabled arms.
`role_alias_identity_shared` has no package cache and recorded zero
typed hits or package-cache writes with either policy. The three
fixtures retained their cold roundtrip checks, compiler invocation
counts, law test commands, and identical authored warning payloads
after removing command arguments. No host runner executed. These
measurements cover individual fixtures.

On the regular dispatch path, a private declaration added after the
baseline build in either the authored module or a materialized dependency
failed the authored warning check with the same diagnostic as an
uncached check. Restoring those files restored the passing warning
verdict. The separate law fixture discharged all three named equiv
blocks with the cache-enabled fallback.

## Runner compile profiles

Source: `ci/infra/kio-test-runner-rs/src/shared/opt_profile.rs`.

The one perf-only lever they invited — threading rustc `-C codegen-units` on the `optimized` profile, where codegen dominates more than at `opt-level=1` — was **re-measured and rejected**: on the largest emitted crate (`dyn_load_prime`, cache-miss, several iterations) codegen-units 1 vs nproc is a wash (~1.00x) at both `opt-level=1` and `opt-level=2`, because rustc's front end is single-threaded and codegen stays a small fraction even at `-O2`. It is therefore not threaded on any profile.

### Haskell executable builds

The Haskell runner publishes one host executable. Its private `cabal.project` sets
`shared: False` so Cabal builds each generated library once for that executable.
Both `v2-build` and `list-bin` read this project, and its bytes participate in the
runner cache key. The distributed Cabal library retains its normal build settings.

On Linux with GHC 9.10.3 and cabal-install 3.16.1.0, the runner at `cb40fb269a`
and the runner with this project setting built identical emitted packages in
separate empty caches. Times cover the complete runner invocation, including
the host program. The ordinary case used two cold runs per version in opposite
orders. The two-package case used one cold run per version.

| Golden | GHC profile | Mean wall before / after | Mean CPU before / after | Library `.dyn_o` files before / after |
| --- | --- | --- | --- | --- |
| `exec_comptime_literal_constructors` | `default` (`-O0`) | 5.89 / 5.33 s | 6.07 / 5.48 s | 10 / 0 |
| `ffi_two_packages_coexist` | `optimized` (`-O2`) | 7.95 / 7.47 s | 8.19 / 7.71 s | 18 / 0 |

Both versions produced the checked host output after Cabal's build directory
had been removed, including when the executable was copied to a fresh directory.
A warm invocation made zero Cabal calls. Each profile received a different cache
key after the project setting changed. These measurements cover cold Haskell
runner builds on the measured platform.

## Invocation-local Go emission object cache

On Linux amd64 with Go 1.27.4, two previously isolated emission clients
(`zero_nominal_payload` and `nested_stage_source_owner`) ran
`go test -x -count=1` against the same pre-emitted packages. The Kio generator
was `bd9d73c627da51c37c4ff134f0a196729f9fe90e`. Package emission stayed outside
the timed region. Both arms ran offline with CGO disabled and with the
same pinned toolchain and per-case scratch. The isolated arm started with
two empty build caches. The shared arm started with one empty build cache
and reused it for the second client.

| Client order | Isolated wall | Shared wall | Go compiler commands |
| --- | ---: | ---: | ---: |
| Zero nominal, then stage owner | 11.24 s | 5.59 s | 264 → 135 |
| Stage owner, then zero nominal | 10.78 s | 5.63 s | 264 → 135 |

All test executions passed. An inherited-cache control, `source_owned_rows`,
ran `go run -x .` in 0.08 s with an already warm cache for that exact client
and in 0.42 s with the invocation cache populated only by the two preceding
clients. It produced the same output and ran zero vs two compiler commands.
This comparison measures the cold pair's repeated compilation and the
separate warm-client tradeoff. It gives no whole-gate timing estimate.

The [emissions orchestrator](https://github.com/jdevuyst/kio/blob/c2f43327c737bd25c4ddeb94bfc50ebd2bf1ca9a/ci/checks/orchestrators/emissions-tests.sh)
owns the temporary cache directory. Native clients retain their distinct test
invocations, including the stage-owner case's separate rejection check.
Independent test runners retain their own cache policy.

## Python installed-package emission test

The `python/native_packages` fixture builds two wheels from the generated
package directories in normal namespace order. With the namespaces swapped,
it builds both wheels from source distributions. Both installs exercise the
runtime, positive and negative typing checks and independent uninstall. The
reinstall control rebuilds the one package with changed source. This cuts
package emissions from ten to seven, wheels from eleven to seven and source
distributions from four to two.

On Linux with the same Kio executable (`bd9d73c627`), Python 3.12.16,
Pyright 1.1.411, mypy 2.4.0 and the same offline setuptools 78.1.1 wheel,
all four A/B/B/A runs produced the expected host output. The original
fixture at `02a3429fed` took 34.98 and 27.41 seconds. The revised fixture
took 23.13 and 23.79 seconds. The first original run had higher wall time
than the second. Both adjacent comparisons improved. In those same runs,
user-plus-system CPU was 29.04 and 31.02 seconds for the original and
26.42 and 27.28 seconds for the revised fixture.

## Native resource engine and adaptive compiler feedback

Source: `ci/infra/kio-ci-scheduler-rs/`, reached through `ci/schedule.sh`.

Keyed bootstrap reuse and inherited readiness-hook reuse retain their separate discharges: cold Linux prepare measured 2.19 seconds / 208,052 KiB versus about 0.31 seconds for warm resolve, and canonical inherited re-entry invokes zero readiness children rather than one. Those measurements give no credit to feedback.

Pressure backoff resets the adaptive target to one instead of halving it: a
high target can otherwise still admit another producer while pressure is
observed. Deterministic policy and admission tests cover that distinction,
one-producer progress, and paced healthy recovery. This is admission control,
not a bound on the memory growth of already-running producers.

A counterbalanced `A1/B1/B2/A2` comparison screened normal-path overhead using
`exec_host_loop_map`, `exec_host_loop_fold`, `exec_recursive_type_groups`,
`exec_dict_fold_list_interop`, `exec_qualified_poly_call`, and
`ffi_export_poly_roundtrip` on Rust, Go, Java, Swift and Haskell. Each arm used
the same compiler and target-language tools, default admission, a fresh runner
artifact cache, and matching scheduler and native-runner binaries for its policy.
Configured compiler caches were preserved; native runners used no compiler
wrapper. All 120 case/backend rows passed. Every arm admitted the same 42 native
compiler commands and 50 Kio commands. Wall times were 51.21/50.24/50.89/49.94
seconds: baseline mean 50.575 seconds, repaired mean 50.565 seconds, with no
meaningful difference in this workload. Before/after Linux memory-pressure
snapshots reported zero `avg10`; these snapshots and admission traces do not
establish the cost of sustained pressure or whole-broad-gate equivalence.

### Selective large-native-input admission

Source: `ci/infra/kio-ci-scheduler-rs/src/compiler_admission.rs` and the
Rust, Go, Java, Swift and Haskell test-runner compile adapters. Candidate
`498312282a659d474b65bd0adabfa18f963e73a5` is compared with its parent
`fc1b5f5c32925dbac443fccaaf398ae4054039d5`.

The extra one-root restriction applies only to complete project-source
closures of at least 6 MiB. Smaller and unmeasured inputs keep ordinary
fixed/adaptive admission. Counts include assembled drivers and the sources
behind linked local artifacts; they are computed for the invocation, not
stored in an inventory or learned across runs. Existing retained source
buffers supply most counts. Rust coexistence additionally collects and drops
each package's source buffers once. This is a source-volume precaution, not a
RAM estimate: a large but cheap input can be unnecessarily serialized, while
a small or unmeasured input can still consume substantial memory.

A focused ordered control/candidate pair ran the same nine case oracles:
`exec_dyn_load_exact_descriptors` on Haskell, `exec_hello_world` on all five
native routes, the `dyn_load_prime` POC on Rust,
`exec_dyn_load_wrapped_params` on Go, and the Rust
`forall_residual_stages` emission. With one common frozen Kio binary, matching
target-language tools, default admission and fresh private runner-artifact
caches, all passed in 159.52/159.51 seconds. Each arm completed eleven observed
runner-native commands plus two direct Rust compiles. In the candidate, the
ten small native commands and both unmeasured direct compiles ran during the
9,227,567-byte Haskell compilation. The Rust package-plus-driver and Go
negative controls measured 4,829,195 and 4,392,966 bytes respectively.
This pair establishes practical parity, not a throughput gain; shared compiler
and operating-system caches were not reset.

A candidate-only two-heavy row added Haskell `exec_dyn_load_host_callback`
and retained the five-route Hello burst. All seven oracles and nine observed
native commands passed in 239.12 seconds. The second heavy request, with
8,915,820 source bytes, waited 89.437 seconds on `native-tree-active` and
started after the first heavy compiler ended. Their separately observed
maximum RSS values were 6,307,376 and 6,218,160 KiB. This measures exclusion
of the risky overlap, not aggregate memory saved or an OOM prevented. Small
compiles overlapped the first heavy but finished before the second queued;
bypass of an already queued heavy is established by deterministic tests,
not by this runtime row.

The ordinary broad comparison used one warm checkout, separately copied and
verified identical initial native-cache contents, formatter seed `20261019`,
and the following command without work/compiler-capacity overrides:

```sh
sh ci/all.sh SAMPLE_IMPL --impl-seed=20261019 --case-seed=20261019 \
  --gen-seed=20261019 --gen-count=200
```

Both arms passed all 91 checks: control 2,089.89 seconds (34:49.89), candidate
1,775.99 seconds (29:35.99). The candidate's observed wall time was 15.0%
lower, but this is not an isolated scheduler speedup. Control ran first;
normal compiler/runner preparation remained inside both gates. The candidate
started with the control's final build products, and its all-feature test
compilation took 36.10 seconds versus 3m50s for control. Shared compiler and
OS caches and changed Git provenance also limit attribution. The result is a
bounded ordinary-gate cost screen, not a cold-build or full-matrix timing.
Selections, baseline/tool identities and completed case results matched, as
did the normalized command multisets of all 654 native compilations per arm.
Both gates used identical temporary cache-routing and formatter-seed edits;
their dirty trees therefore skipped the file-ownership subcheck. Both edits
were restored byte-for-byte, and the separate clean-tree GitHub lint passed
the actual file-ownership check.

The broad traces also expose a real false-positive cost: one measured-large
Java compilation waited 188.492 seconds while a large compilation held the
precaution slot, although the six large Java commands themselves took only
about 3–5 seconds each. Source volume does not distinguish those cheap jobs
from the observed 198.12-second Swift package compilation. The shorter candidate
runtime therefore does not prove isolated scheduler nonregression or eliminate
this individual latency cost.

The delayed Java workload was `exec_dyn_load_type_only_contract`, with
8,660,086 source bytes. Its candidate compilation took 2.96 seconds and peaked
at 306,056 KiB RSS. The control's matching command took 2.48 seconds at
351,440 KiB RSS and ran entirely within the Swift `exec_dyn_load_wrapped_params`
package compilation (211.76 seconds, 2,285,476 KiB RSS); both exited zero.
Thus the retained control already demonstrates successful overlap for this
pair. These are individual process peaks, not simultaneous aggregate memory
or a bound for other Java inputs, compiler versions or environments.

`native_input_classification_edges_unknown_and_overflow`,
`ordinary_root_passes_a_blocked_native_waiter`,
`native_release_restores_fifo_and_cancellation_exposes_next_waiter`, and
`native_class_preserves_aggregate_fixed_and_adaptive_ceilings` guard the shared
policy. Production-adapter tests cover upstream sources, drivers, coexistence,
cache hits and inherited leases; omitting either Java driver's contribution
was observed to fail its boundary test. The measured benefit is controlled
heavy-root overlap with retained light-work concurrency, not faster compilation.
Whole Cargo invocations, internal compiler fan-out and unmeasured commands
remain outside the extra restriction. Native measurements were on Linux;
they do not establish macOS/Windows resource behavior or universal OOM safety.

### Within-run native-memory prediction experiment

Collection candidate `688bd8245b571b99cd3e0bfad6a19996135d1f22`, based on
`7bd128ab1`, adds opt-in input receipts without changing admission, cache keys
or coverage. One ordinary `SAMPLE_IMPL` gate, with all three seeds set to
`20261021`, 200 generated programs, existing caches and default concurrency,
passed 91/91 checks in 2,505.40 seconds (41:45.40). This is collection and
integration evidence, not a scheduler-speedup comparison.

The collection contains 611 authenticated requests and 437 usable successful
memory observations. The other 174 observations measure Rust cache-wrapper
clients rather than compiler memory and are excluded from training and error
metrics, not from the request inventory. There are no missing joins, failed or
censored commands, or incomplete source receipts. Cache hits and native commands
outside the runner's observation boundary are not counted. Measured tools include
GHC 9.10.3, Go 1.26.9/1.27.2, Java 21.0.12.1, Rust 1.99.0 and Swift 6.0.3/6.4.

The frozen comparison trains only on successful same-cohort compilations that
completed before each request. Cohorts separate compiler identity, target,
stage, flags and resource environment. The size-only ridge model predicts log
peak memory from log input bytes. The richer ridge adds compiled-byte share,
largest-file share, `log1p` nonblank lines, and `log1p` raw `(` and `<` counts. These
counts include strings and comments; they are not parsed syntax or a complete
dependency graph. Both require eight prior observations, use ridge coefficient
1 and standardize from prior data only. Point predictions and a fixed 1.5
multiplier are reported separately; the multiplier is not a safety bound.

| Model with 1.5 multiplier | Predicted requests with usable outcomes | Underestimates | Worst actual/predicted ratio | Largest deficit |
| --- | ---: | ---: | ---: | ---: |
| Prior maximum | 426 | 7 | 22.43 | 7,199 MiB |
| Nearby-size envelope | 376 | 1 | 1.055 | 14 MiB |
| Size-only ridge | 369 | 6 | 13.09 | 5,653 MiB |
| Richer ridge | 369 | 6 | 11.22 | 5,575 MiB |

The two ridge rows use identical requests and training membership. Without the
multiplier, size-only underestimates 194/369 and richer 196/369; maximum
overprediction rises from 2.27 to 10.67 times actual memory. On the 348 requests
predicted by every model, both multiplied ridge models have zero underestimates,
but that intersection excludes the difficult extrapolations. It does not
establish safety on the full workload.

One GHC compilation used 6,120 MiB versus predictions of 468 MiB from size-only
and 546 MiB from richer features, including the multiplier. A Swift package
used 2,242 MiB versus 257 and 274 MiB respectively. The largest GHC compilation
used 7,535 MiB with only four completed prior observations: both regressions
abstained, while the prior maximum predicted 336 MiB. First large requests can
arrive while relevant earlier compilations are still running.

The nearby-size envelope requires two prior inputs within a factor of two in
size and scales their maximum memory conservatively. It abstains on all ten
inputs of at least 6 MiB, including the three cheap Java compilations. Its lower
underprediction rate therefore does not demonstrate relief of the large-input
serialization cost that motivated the experiment. It predicts 376/611 requests;
the ridge models predict 369/611. Ordinary missing history remains significant.

Feature collection and hashing total 5.86 seconds over the recorded invocations;
the offline comparison takes 0.48 seconds. A separate 20-pair no-op probe measures
a 44.17 ms median added cost for the temporary Python observer, including its
startup. These are distinct boundaries, not an isolated whole-gate slowdown.
Linux `wait4` reports a maximum child/process RSS, not simultaneous process-tree
memory; no result establishes aggregate-memory admission safety or portability
of memory estimates to another platform.

Decision: do not adopt these predictors or the production receipt collector.
The richer features do not establish a useful improvement on the dangerous
cases, and the cautious alternative does not cover the relevant large jobs.
The collector repairs evidence attribution but does not itself improve
scheduling; this result does not justify its lasting maintenance cost. Preserve
the experiment and measurements without changing live admission. This rejects
the tested candidates, not all within-run learning approaches.

### Polling deep work queues

The fixed-work scheduler checks whether a live FIFO predecessor is still
pending before repeating a full claim scan. An active marker takes precedence
if both state markers are present. Only a full scan admits a job.
In a Linux A/B/B/A comparison against `02a3429fed` (Rust 1.99.0,
development profile, no debug info or incremental builds), eight shell jobs
held the slots while 24 more queued in a fixed order. Each arm used a fresh
claim store. After one queued job was killed, a barrier was queued, and
the holders spent three seconds waiting for release. One holder and its
child were killed at release. Every arm admitted the barrier first and
finished all 23 surviving jobs. A separate single-slot control preserved
FIFO order for ten jobs on each binary.

| Measurement | Original, first / last arm | Predecessor check, middle arms |
| --- | ---: | ---: |
| Scheduler and shell child CPU | 3.286 / 3.369 s | 1.461 / 1.572 s |
| Median short-job start after barrier release | 129 / 109 ms | 92 / 97 ms |
| Last short-job start after barrier release | 245 / 228 ms | 150 / 155 ms |
| Wall time including the three-second hold | 3.268 / 3.240 s | 3.166 / 3.192 s |

Child CPU fell by 54% in this fixed workload. Full-gate timing is measured
separately.

### Reading typed output plans before compiler admission

The corpus compiler proxy at `02a3429fed` required a compiler permit for
both `debug build-output-plan` and the subsequent build. Running the
manifest-only query directly leaves the actual build under admission. The
compiler-proxy self-test holds the only slot and checks that the query can
finish while a typed build and a different debug command wait.

A Linux trial used the same binaries, warm caches, default adaptive compiler
admission, and 24 regular goldens selected with implementation seed
1129876268. Twelve ran TypeScript, eight ran Python and four ran JavaScript.
All 48 case and invariant verdicts and their implementation assignments
matched across a warm-up, an A/B/B/A block and a B/A/A/B block.

| Mean over four runs per version | Original | Direct output plan |
| --- | ---: | ---: |
| Whole 24-case invocation | 18.148 s | 17.308 s |
| From worker dispatch to completion | 8.060 s | 7.231 s |
| Child CPU | 46.139 s | 45.593 s |

Each block improved in mean wall time. Individual wall times overlapped.
The worker interval fell in all four adjacent comparisons.

## Cargo freshness during manual and grammar checks

The bundled manual build watches each tracked source and the Git index for
membership changes. The highlight check regenerates the parser in its
private build directory and compares the generator outputs with the
checked-in files before compiling its WebAssembly parser.

On Linux, two checkouts of `02a3429fed` used Rust 1.99.0, Tree-sitter 0.26.9,
and `cargo check --locked --no-default-features --features prime,cli --lib`.
The comparison read the actual library freshness flag from Cargo's JSON
and the dirty reason from its verbose log. Each column used its own
settled warm build.

| Trigger | Original | Tracked manual paths and isolated generation |
| --- | --- | --- |
| Warm check | 0.71 s, fresh | 0.68 s, fresh |
| Write ignored site output | 3.02 s, dirty (docs directory) | 0.66 s, fresh |
| Regenerate identical parser and run Git status | 2.97 s, dirty (Git index) | 0.67 s, fresh |

The original generator rewrote six tracked files without changing their
bytes. The revised check preserved their timestamps and rejected a stale
`parser.c`. Staging a pre-existing ignored file, editing its contents,
renaming it, and removing it from the index all rebuilt with the expected
manual bytes. The final archive and inventory matched the control. A warm
switch to a relative `GIT_INDEX_FILE`, edits to that index and switching
back also produced the expected manual contents with the default index
untouched. Unchanged repeats stayed fresh. These measurements cover a library check. The measured seconds cannot be
extrapolated to a full test-profile build.

## Standalone Cargo compiler-only admission

Source: `ci/cargo.sh`.

Recorded result: in a counterbalanced `ABBA` measurement using fresh equal-shaped targets, an actual independent test-runner build overlapped the golden reduced-Prime prebuild. Total wall time fell from 36.862/36.855 seconds with the former barrier admission to 29.333/29.609 seconds with compiler-only admission (20.0% by arm medians); a waiting one-slot work marker fell from about 36.626 seconds to 0.055/0.045 seconds. Summed process-tree CPU was 70.83–71.56 seconds with the former admission and 68.63–68.92 seconds with compiler-only admission; trial-wide aggregate peak RSS was not measured. A sampled broad gate with the same seeds and `--jobs=8 --compiler-jobs=2` completed 53/53 tasks in 3,512 seconds versus a retained 4,482-second baseline; because sampled implementation assignments can differ, this broad result is integration and critical-tail evidence rather than the causal comparison. Rust tests in `resource_admission`, `held_resources`, and `compiler_admission` pin concurrent resource policy, canonical nesting order, inherited-lease retention, and scheduler re-entry; `schedule-entry-selftest.sh` pins only shell-facade dispatch, state discovery, argument/stdin transport, explicit bypass, and Cargo opt-in plumbing.

## Persistent corpus-tool Cargo targets

Source: `ci/checks/orchestrators/lib/common.sh`.

Recorded result: on exact compiler base `e04c9ccc5ba7be34efa24e510b313d30258f367b`, four cold-target arms compared four concurrent former private-target builds with four concurrent production helper calls in counterbalanced `A1/B1/B2/A2` order. Every arm used four work slots, two fixed compiler producers, default Cargo incremental behavior, no whole-Cargo serialization variable, and the same Prime-only `kio-prime` command. No compiler wrapper was configured and every arm recorded a zero sccache-stat delta. Median wall fell from 83.530 to 40.490 seconds, saving 43.040 seconds (51.526%); both adjacent pairs improved by 51.633% and 51.423%. Median user-plus-system CPU fell from 317.405 to 83.460 seconds, saving 233.945 seconds (73.706%); median maximum RSS fell from 2,799,768 to 2,772,182 KiB. At each cold arm's end before cleanup, median allocated Cargo-target storage fell from 6,088,085,504 bytes across four control targets to 1,521,948,672 bytes in the persistent candidate target (75.001%), while all 16 private copies were 203,201,304 bytes with SHA-256 `aaffe40b188befa1223c4576d9083ded5b7b1f970557f99caa58d4c4f415c3af` and every caller exited zero. Candidate arms also recorded negligible memory pressure, no live swap-out, and no cgroup OOM-counter change; control and candidate receipts include per-second CPU/memory/I/O telemetry. The measured production diff had SHA-256 `4e0a0305bbe60da5e7fb3d5778d6b43c185144c334fbbdee0f6d565e1e28c3eb`; the later input-validation-only rejection of exact `.` and `..` keys does not fire for the measured `kio-prime` key and leaves its target, build, and copy path unchanged. This focused build-and-copy measurement gives no broad-gate credit.

## Bounded-pass `run-tests.sh` worklist construction and shared package preflight

Source: `ci/run-tests.sh`.

Recorded result: on the same 1,089-golden fake-compiler fixture, setup before worker
  dispatch fell from 33.26s to 10.87s for one implementation, from 171.85s to
  6.29s for `SAMPLE_IMPL` over eight implementations, and from 95.93s to 4.85s
  for the exact eight-implementation matrix. Under matched process tracing,
  process-creation calls fell from 22,349 to 1,161 (94.8%). A follow-up made
  target indexing consume only already-filtered cases: on a 1,095-case,
  1,857-manifest, 43,661-file golden tree, an anchored exact-filter zero-unit
  run fell from a median 11.095s to 10.585s wall and from 11.760s to 11.225s CPU
  across eight counterbalanced warm samples per arm (4.6%); the corresponding
  full-corpus target-index microstep changed from 0.297s to 0.355s per pass, so
  a more complicated hybrid path was not justified. The shared-inventory
  measurement compared against the earlier case-marker traversal's one
  subprocess per case. Four warm `ABBA BAAB` samples over the natural
  1,218-case / 1,194-package golden tree measured the old case traversal plus
  sort at median 7.195 seconds wall and 7.165 seconds user+system CPU, versus
  0.310 and 0.305 seconds for shared discovery, classification, and case
  sorting (95.7% lower for both); median peak RSS changed from 8,316 to 8,492
  KiB (+2.1%). The shared discovery emitted 319,511 bytes. This microstep
  excludes the subsequent per-selected-case workdir/sentinel probes, bounded
  awk join, and manifest target parsing and gives no broad-gate credit; the
  retained timing table has SHA-256
  `c5f9ba006f6bf7d4a72a7d81c862a7ee625f121926257e05cbbfc29072efc207`.
  A matched production-path check then compared exact base `feab3d91b` with
  candidate `2418c810e` over the same full corpus while selecting one exact
  standard case and one fake compile-only implementation. After one warmup per
  arm, four `ABBA BAAB` samples measured the complete harness invocation at
  median 8.690 seconds wall and 8.825 seconds user+system CPU for the old path,
  versus 1.965 and 2.055 seconds for the candidate (77.4% and 76.7% lower).
  Median peak RSS changed from 46,466 to 46,566 KiB (+0.2%), and all eight
  output logs were byte-identical. This setup-and-one-no-op-unit measurement
  gives no compiler, runner, or broad-gate credit; its timing table has SHA-256
  `548fc766ec0871ca74a1de208dd256e21bcc545b51395f03a5c4c41fc8ef0dc3`.
  `run-tests-predispatch-selftest.sh` pins the preserved worklist contracts,
  the exact missing/symlink/nested/multiple/workdir-symlink package
  classifications, pre-dispatch enforcement for a compile-only standard row,
  generated-descendant/out/target/hidden pruning, discovery-root marker
  non-pruning, standard package-identity transport, custom and test-only
  exemptions, and the exact two corpus/final-marker `find` processes.

## Exact-name selector batching

Source: `ci/run-tests.sh`.

Recorded result: on a 1,089-case fixture with 32 anchored selectors and the sole hit last, four measured samples per arm after one discarded batched warmup in counterbalanced `ABBA BAAB` order produced median wall times of 88.070 seconds for the legacy loop and 6.285 seconds for the batch path (92.9% lower), with `min(legacy)=87.518` greater than `max(batch)=6.441`. Matcher invocations fell from 34,848 legacy comparisons to one batch process. Every arm had byte-identical stdout, stderr, status, and selected-case output, and tripwire tools proved that no case compiler or runner work executed. Scaling only the separated lower bound and pessimistically debiting all measured batch time as pattern-scan growth gives a conservative 341-selector saving of 801.774 seconds after a 62.198-second debit. Unfiltered runs bypass this optimization, so the measurement gives no broad-gate credit. `run-tests-predispatch-selftest.sh` pins exact-path/order parity, safe-classifier firing and no-op behavior, general-regex fallback, clean no-match handling, diagnostic/partial-output fallback, Prime/dynamic/exclusion interactions, bounded matcher processes, path forms, and mutation-live causals.

## Golden Kio' roundtrip multi-target batching

Source: `ci/checks/per-case/kio-prime-roundtrip.sh`.

Recorded result (deterministic operation counts): on the fixed cohort of 32 regular, 3 Prime, and 4 dyn-load-prime executions, its 35 regular + Prime roundtrip rows reduced producer compiler transactions from 70 to 35 and total roundtrip compiler invocations from 105 to 70, including unchanged reduced builds. This evidence makes no wall-time, CPU, RSS, latency, or O(1) claim. `ci/checks/repo-lint/kio-prime-roundtrip-batching-selftest.sh` is the causal firing guard; it pins the combined request, fail-closed fallback, inapplicable-target skip, failure attribution, independent verifier, and byte-for-byte comparison.

## Exact public bridge scope for scripted dynamic-load hosts

Source: `test-data/goldens/00_success/exec_dyn_load_*`.

The original one-case discharge used exact base `34b723e3939db0bf17d46c0864b9a168ae2d7d18`: three runner-cache-disabled control trials were interleaved with a conservative narrowed candidate before three immediately following trials of the final exact-eight `exec_dyn_load_exact_descriptors` manifest. Every control and exact-final trial ran that one anchored Haskell golden with the same compiler binaries, GHC `-O0`, and the native compiler observer; all six passed the runtime golden and invariants, every control emitted SHA-256 `959623fabe30e07d16876ef803bc0154ab9b5439254888beb3a0aa64b5b42169`, and every exact-final trial emitted SHA-256 `30a0aeefd22bd426ccc8fb36c9a60edd3b57b40b13784e5c42c0ce2f94ef1902`. Median whole-case wall fell from 532.98 to 205.63 seconds (61.419%), and median summed user-plus-system CPU fell from 753.29 to 415.28 seconds (44.871%). Median GHC wall fell from 385.83 to 64.61 seconds (83.254%), median GHC CPU from 387.81 to 64.87 seconds (83.273%), and median peak RSS from 5,953,156 to 3,506,336 KiB (41.101%); every compiler reported zero swaps. Generated Haskell fell from 41,445 lines / 21,961,471 bytes to 6,779 lines / 10,101,357 bytes. The control and exact-final manifest SHA-256 values are `9df613fd5fd39ff8bf4a546c910029b19dbae6ec8585a877c0cf3d25c752d6ad` and `0b75030a7c1c5a1c810d553eb4372640a2182dd5f261d0a38f699e99aa96f9f3`.

  Generalization discharge: on exact base `c13bdb6c1`, an anchored runner-cache-disabled Haskell comparison covered `exec_dyn_load_exact_descriptors`, `exec_dyn_load_host_callback`, and `exec_dyn_load_type_exports` with `--jobs=3`, `--compiler-jobs=2`, and GHC `-O0`. The control arm, with `exec_dyn_load_exact_descriptors` already exact-eight and the other two manifests still overbroad, measured 461.59 seconds wall, 1,237.52 seconds summed user-plus-system CPU, and 5,853,500 KiB peak RSS. After one discarded candidate warmup, the arm with all three manifests exact-eight measured 267.13 seconds wall, 745.92 seconds CPU, and 3,632,116 KiB peak RSS: reductions of 42.128%, 39.725%, and 37.950%, respectively. Every runtime and invariant row passed in both measured arms. These focused measurements give no broad-gate credit. `dyn-load-host-surface.sh` derives the complete scripted-host cohort structurally, validates its canonical source and fixed protocol fail-closed, and enforces the exact root bridge surface; its self-test is the causal firing guard. The unchanged fixed runner remains the independent sufficiency oracle, and the custom typed-cache cohort independently snapshots its reviewed 26-script subset.

## Phase-local dynamic-Prime driver preparation

Source: [ci/checks/orchestrators/golden-tests.sh](https://github.com/jdevuyst/kio/blob/c2f43327c737bd25c4ddeb94bfc50ebd2bf1ca9a/ci/checks/orchestrators/golden-tests.sh).

A retained ordinary-gate trace
  measured 265.75 seconds of FIFO compiler-admission wait for this preparation
  before any regular case ran. Deferral removes that dependency from regular
  and direct-Prime readiness, not necessarily from the whole-gate critical path.
  The existing `coverage-policy-selftest.sh` fixture records regular, Prime,
  driver, dynamic order; restoring eager preparation fails that guard.
  Selected-group controls, a driver exit 17 that prevents dynamic execution,
  and an earlier phase exit 29 that survives later successful phases pin
  selection and failure behavior. No extra scheduler, cache, worker or phase
  protocol is introduced; total gate time remains a separate observation.

## Case-marker shell directory extraction inside shared discovery

Source: [ci/run-tests.sh](https://github.com/jdevuyst/kio/blob/c2f43327c737bd25c4ddeb94bfc50ebd2bf1ca9a/ci/run-tests.sh).

Recorded result: on exact base `feab3d91bc26e2dc7b0282510f76abc2418e3fb5`
  and the natural 1,218-case golden tree, four matched samples per arm in
  counterbalanced `ABBA BAAB` order produced byte-identical sorted case paths.
  Median wall time fell from 7.050 to 0.165 seconds (97.660%, 42.7x), with the
  slowest candidate at 0.18 seconds below the fastest baseline at 6.60 seconds.
  Median user-plus-system CPU fell from 7.065 to 0.155 seconds (97.806%); median
  maximum RSS rose from 8,030 to 8,180 KiB (1.868%). The change removes 1,218
  one-file `dirname` subprocesses while retaining the same `find` and `sort`
  passes. The measured production patch has SHA-256
  `c884ac66ef714b01c7db5c4a31d4fecb3aea296757d9a097d839d8cab59c9405`.
  Measurements of earlier discarded designs are excluded from these measurements.

## Batched Prime-marker source discovery

Source: [ci/checks/per-case/prime-marker.sh](https://github.com/jdevuyst/kio/blob/c2f43327c737bd25c4ddeb94bfc50ebd2bf1ca9a/ci/checks/per-case/prime-marker.sh).

The discovery-only comparison uses the workdirs
  of `exec_dict_fold_list_interop`, `root_module_header_minimal` and
  `build_intrinsics`, in that order under `test-data/goldens/00_success/`.
  Baseline commit is `3504053d874b07cd92c1db700b9a0a39f87eeb5d`; measured
  production-script SHA256 is
  `8a7b52745a7bcd7c766e5109f04492f1062e86f1119f4fc3d28218c52d44c205`.
  With one warmup per arm and four counterbalanced `ABBA` samples, each sample
  repeats those three workdirs 16 times (48 discovery transactions). Median
  wall was 10.270 versus 2.065 seconds (79.89% lower), user-plus-system CPU
  10.835 versus 2.290 seconds, and peak RSS 11,904 versus 11,938 KiB. Every
  sample returned zero with byte-identical ordered candidate lists and empty
  stderr. These are exact discovery-prefix timings, not compiler, verifier,
  whole-check or broad-gate savings.

## Package-only optimization of CI compiler snapshots

Source: [ci/checks/orchestrators/lib/common.sh](https://github.com/jdevuyst/kio/blob/c2f43327c737bd25c4ddeb94bfc50ebd2bf1ca9a/ci/checks/orchestrators/lib/common.sh).

Initial opt0→opt1 discharge: on source
  `1d2f3f1a0378da6d84b23fca3abf38e62a5b05dd`, one ordered
  matched A/B over the exact Java `exec_dyn_load_exact_descriptors`,
  `exec_dyn_load_curried_signature` and `exec_tuple_projection_effect_order`
  cases reduced whole-harness wall from 175.37 to 111.29 seconds (36.5%).
  Cold loader build, owned-equiv test and receiving-warm build changed from
  69.79/65.24/27.25 to 43.55/40.59/14.43 seconds; cache keys, generated-shape
  counters and all runtime/invariant results matched. All three native
  compiler calls ran in each arm, taking 4.69 versus 4.62 seconds in total.
  The ordinary `circuit_netlist_eval` Java control passed in 11.43 versus
  8.43 seconds. These ordered pairs include order and instrumentation effects;
  they are bounded measured wins, not confidence-bounded speedup estimates.
  Initial Full preparation cost 136.93 seconds with warm dependencies, and
  reduced preparation was approximately 73 seconds. A real warm leaf-edit
  rebuild increased from 21.14 to 40.87 seconds, so preparation and rebuild
  costs must remain part of the comparison. The adopted ordinary
  `ci/all.sh SAMPLE_IMPL` gate took 1,994.24 seconds; charging both initial
  preparations gives approximately 2,204.17 seconds versus a retained
  3,427.55-second warm baseline. Different case/backend draws prevent a causal
  whole-gate speedup claim, and warm dependencies prevent a cold-checkout claim.
  The opt1→opt2 comparison on source
  `f6c91e38554dd27235e360801d3c93e25f7d767a` used one ordered, counter-free
  exact Python `exec_dyn_load_exact_descriptors` harness pair with all eight
  per-case checks. Wall changed from 84.05 to 54.09 seconds (35.65% lower),
  user-plus-system CPU from 212.79 to 109.63 seconds; both runtime and
  invariant rows passed, with identical source, inputs and observer binaries.
  Each arm used a fresh ordinary authenticated loader cohort and the same
  host-runner cache. There is no memory-saving claim. Full/reduced preparation
  totaled 120.70 seconds for restored opt1 artifacts versus 221.75 seconds
  for new opt2 artifacts, with warm dependencies; those are different initial
  states, not a matched cold-build premium. An identical real warm leaf-edit
  rebuild took 74.43 versus 79.97 seconds, and 224.84 versus 347.23 CPU seconds.
  That bounded edit does not represent every compiler change. Preparation,
  restoration (71.33 seconds) and rebuild costs remain separate from the
  execution win;
  this pair does not establish a whole-gate speedup or amortization across
  the broad corpus's warm cohorts.

## Authenticated dynamic-loader typed-cache cohort

The regular golden harness shares a run-scoped typed-module cache among the
scripts authenticated by `ci/checks/orchestrators/custom-typed-cache/exec-dyn-load-goldens.tsv`.
Fifteen additional loader scripts use private temporary package trees, invoke
ordinary compiler commands and the fixed host runner, and do not manipulate the
shared cache. Their exact script object IDs extend the existing authenticated
cohort; the harness still snapshots and validates every listed script before
running it.

An ordered comparison selected twelve loader cases on the JS runner: four
already in the cohort (`alias_imports`, `type_exports`, `wrapped_params`,
`diagnostics`) and eight newly added (`applied_literal_alias`,
`arrow_result_parentheses`, `binding_origins`, `bool_specialization`,
`boolean_operands`, `conditional_types`, `identity_alias_stages`,
`named_import_records`); each name has the `00_success/exec_dyn_load_` prefix.
Each arm invoked `ci/run-tests.sh` with the canonical goldens directory, a
single `kio@js` implementation using the fixed JS runner, the existing custom
cohort option, and anchored filters for those twelve names. The baseline used
the original 26-entry manifest; the candidate added the eight selected IDs.
No case-binary checks were supplied to this isolated runtime comparison.
Both arms used the same frozen
opt2 compiler from source `ac7977d7e48e78ddb899a40c65d5ebe725300681`, the same case inputs and fixed host runner,
default eight-worker dispatch and adaptive compiler admission, and a fresh
run-scoped typed cache. All twelve runtime cases passed in each arm. The
existing cohort took 135.57 seconds wall and 907.65 seconds user plus system
CPU; the expanded cohort took 99.51 seconds wall and 665.03 seconds CPU.
Peak RSS was 2,054,292 and 2,023,536 KiB respectively. This single ordered pair
includes normal operating-system cache and order effects; it measures the
selected workload, not a whole-gate speedup or every host backend. The compiler
and JS runner SHA-256 hashes were `37449bb61c20d8b9534e7621040bf3729f01b5068cf475e8e8df0b4684d687b4`
and `5b659f12afa61123a3f500f83ccee4461a607b6634ce1c667c288d4f5ef23227`.

## Website documentation uses the prepared compiler

The website orchestrator uses the existing full-feature compiler snapshot for
example validation and documentation generation. The snapshot retains package-only
opt-level 2, debug assertions and overflow checks, with Cargo fingerprints as
freshness authority. Its lifetime belongs to the website task, and direct Kio
calls retain compiler admission. Standalone website builds keep their ordinary
Cargo route when `KIO_BIN` is absent.

One ordered pair ran `kio --no-cache doc build --html` from `docs/` through
compiler admission, using compiler source
`ac7977d7e48e78ddb899a40c65d5ebe725300681` and documentation from
`a02e2c5ea3be99e35bd95106c460a64fe62b0a26`. The existing ordinary developer
binary took 318.30 seconds wall, 1,641.71 seconds user plus system CPU, and
2,777,084 KiB peak RSS. The existing opt2 snapshot took 72.79 seconds wall,
336.28 seconds CPU, and 2,642,108 KiB peak RSS. Both completed successfully.
Their SHA-256 hashes were
`8fdd5c0c79143c4317e71ea08a842a2cc37ca7cbb693e16bcaa84d99213f5cd8` and
`37449bb61c20d8b9534e7621040bf3729f01b5068cf475e8e8df0b4684d687b4`.

This measures compiler execution on the whole documentation package, with
semantic caches disabled and no competing build. It excludes compiler
preparation and the rest of the website build; the broad gate already prepares
the same opt2 tool key for other consumers. Operating-system caches were not
reset, and the single ordered pair does not establish a causal whole-gate
speedup. Generated HTML was not retained separately between arms, so this pair
does not establish byte equality.

`prepare-docs.test.mjs` checks both invocation routes, argument boundaries,
admission and failure propagation. `lsp-executable-snapshot-selftest.sh` checks
the website's exact compiler preparation and private lifetime, including output
replacement and cleanup after success or failure.

## Ordinary sampled gate after the typed-cache and website changes

Source `6b290a63e363f3f3ad329910c07de6a302cf21ff` passed the ordinary
`ci/all.sh SAMPLE_IMPL` gate: 91/91 groups, 2,176 seconds wall. The run used
implementation seed `667989904`, case seed `1794848241`, generator seed
`2201226477171244282`, and default adaptive resources. Regular goldens passed
1,776 cases and 1,776 invariants; direct Prime passed 463 and 463; sampled
dynamic Prime passed 50 cases and 661 invariants. Golden tests took 2,173
seconds wall and 7,287.1 seconds task CPU, website took 761 and 874.8, and
`kio-rs` hygiene took 982 and 2,329.7. The gate did not meet the 30-minute
objective. This successful run provides an observed reference, not a causal
comparison with earlier gates: tool and cache states, samples and overlapping
work differ. The task CPU figures omit work delegated to a shared compiler-cache
daemon.

## Package-only optimization of CI hygiene tests

The all-features test in `hygiene/kio-rs` has two build choices.
[The memory policy](../ci/README.md#scheduling-history) selects either
Cargo’s ordinary test profile or an optimization override for `kio-lang`
alone. Both enable debug assertions and overflow checks. The argument
test in `ci/tests/checks/hygiene.rs` checks both paths. The measurements
below explain the tradeoff.

On an 8 GiB arm64 host, the two all-features library test binaries at
`46ebd8dbf` listed the same 6,801 tests. Both passed 6,796 and ignored
five. With the ordinary profile execution took 323.57 seconds. With
level 2 it took 79.78 seconds. The optimized test build took roughly
25 minutes with one Cargo job. During nine minutes of compilation,
system swap counters increased by 6.47 GiB in and 5.58 GiB out.
After a later edit, preparing the ordinary library tests took 24.61
seconds and preparing the remaining tests took 18.79 seconds with
warm dependencies. These preparation runs differ in input and cache
state. They show the cost of memory pressure, without establishing
a whole-suite speedup. The matched source edit below also shows why
a single optimized compiler can exceed the available memory.

On source `6b290a63e363f3f3ad329910c07de6a302cf21ff`, frozen all-features
libtest binaries with matching lists of 6,628 tests each ran once, unfiltered,
with default test threads, identical pinned full toolchains and fixed compiler
snapshots. Both passed 6,623 tests and ignored five. The ordinary profile took
343.99 seconds wall and 2,060.40 seconds process-tree CPU; opt-level 2 took
81.10 and 503.26 seconds. Their peak RSS was 1,070,060 and 994,600 KiB. A
third opt-level 1 binary passed the same tests in 149.68 seconds wall and
914.85 seconds CPU, at 1,019,800 KiB peak RSS. This ordered single-sample
screen excludes the build and does not establish a whole-gate gain.

With warm dependencies, the first opt2 libtest build took 241.95 seconds wall,
peaked at 10,164,872 KiB RSS and grew the workspace target by 4,766,412 KiB.
The opt1 build took 220.02 seconds, peaked at 9,533,384 KiB, and added
4,584,580 KiB after the opt2 artifacts were already present. A matched
non-semantic leaf edit rebuilt the ordinary test binary in 29.43 seconds and
4,088,708 KiB peak RSS, versus 98.18 seconds and 8,312,396 KiB for opt2. The
source was restored byte-for-byte. These are ordered, warm-worktree samples;
compiler-cache daemon CPU can escape process-tree accounting, peak RSS is not
an aggregate concurrent-memory bound, and no cold build was measured.

The full focused hygiene check then passed in 452.93 seconds wall, with
2,091.50 seconds process-tree CPU and 8,116,148 KiB maximum child RSS. Its
all-features test preparation took 3m21s and the library suite took 78.22
seconds; all 20 Cargo test-result groups matched the preceding gate's counts,
with 7,064 passed and five ignored in total. The workspace target grew by
8,231,204 KiB during this complete check. It included compiler snapshot
rebuilds after restoration of the temporary edit and was run without competing
builds, unlike the preceding broad gate. These conditions prevent treating its
wall time as a matched broad-gate comparison; the extra preparation, disk use
and concurrent-memory risk remain material.

The ordinary `ci/all.sh SAMPLE_IMPL` gate on
`7580341d2c29e2fb9525933f3b71e0d3b16d8e36` passed all 91 groups in
1,987 seconds wall (33m07s). It used the same three seeds and default adaptive
resources as the preceding gate on `6b290a63e`; the 2,900 implementation
assignments and 2,900 baseline assignments matched exactly. Regular goldens
passed 1,776 cases and 1,776 invariants, direct Prime passed 463 and 463, and
sampled dynamic Prime passed 50 and 661. Golden tests took 1,985 seconds wall
and 7,351.5 seconds task CPU, hygiene took 622 and 698.4, and website took
638 and 970.5. No competing build or performance probe ran. The observed gate
was 189 seconds shorter, but retained caches and scheduling differences prevent
attributing that whole difference to the test-profile change. The 30-minute
objective remains unmet.

## Golden worker tuple parsing and early dispatch

Sources: `ci/run-tests.sh` and
`test-data/goldens/15_macro_error/derive_wide_failed_subgoals/RUN_EARLY`.

A Linux warm comparison used 36 regular golden cases across all eight
native targets, the same compiler and runners per arm, `SAMPLE_IMPL` seed
1129876268, default admission and a shared private runner cache warmed before
timing. Both arms used the development toolchains and omitted the broad
gate's extra per-case checks. Replacing nine per-implementation `awk`
substitutions with one shell `read` produced the following results.

| Order | Parser | Wall seconds | User and system CPU seconds |
| --- | --- | ---: | ---: |
| 1 | Separate processes | 11.781 | 46.876 |
| 2 | One shell read | 11.380 | 44.510 |
| 3 | One shell read | 11.501 | 43.170 |
| 4 | Separate processes | 12.412 | 44.887 |

An independent two-arm comparison added the wide derive diagnostic as
case 37. Both arms used the original tuple parser and the same cases,
tools, cache, seed and default admission. Dispatching the wide case
first instead of last reduced wall time from 73.955 to 66.759 seconds.
All arms passed, with byte-identical ordered reports within each
comparison. The dispatch comparison checked the expected wide derive
diagnostic. In two completed broad runs the
wide case finished alone about two minutes after the remaining regular
cases. The controlled measurements apply to the subsets and establish
no whole-gate time saving.

Each worker also looks up its case directory, compiler, implementation list
and package name in the dispatch table. A Linux shell comparison read every
eighth row of the same 1,780-unit table, for 223 lookups in each run. The
original four field-extraction pipelines and key translation took 7.05 and
7.73 seconds including the lookup. Returning the fields from the lookup and
reading them with shell builtins took 1.39 and 1.42 seconds. Both orders
produced byte-identical fields and scratch paths. Separate controls covered
empty fields and paths containing spaces or backslashes.

## Go semantic-index client checks

The positive host and 15 invalid clients are independent Go packages.
One `go build -p=1 -json` compiles them one package at a time. The case
runs the positive executable and requires the expected diagnostic from
each invalid client's own source file and package. Changing the wrong-role
client to pass the correct role made the case fail on that client.
[Semantic-index host case](../test-data/emissions/go/exact_semantic_indices/run.sh)

A Linux comparison with Go 1.27.4 ran the complete case through
`ci/run-tests.sh` with the same Kio compiler, host sources, format check
and default adaptive admission. Four alternating pairs shared a warm Go
object cache after one warm-up run per variant. A separate pair started
with an empty Go object cache for each variant.

| Complete case | Separate Go invocations | Batched Go invocation |
| --- | ---: | ---: |
| Warm median wall | 6.51 s | 5.15 s |
| Warm median CPU | 9.74 s | 7.15 s |
| Warm median peak RSS | 122 MiB | 134 MiB |
| Cold wall | 9.67 s | 11.13 s |
| Cold CPU | 21.84 s | 21.40 s |
| Native Go compiler admissions per run | 16 | 1 |

Both variants also used two Kio compiler admissions. The isolated cold
run paid for sequential dependency compilation. The emissions suite
shares Go objects across its cases. The wall time saved in a whole gate
depends on which objects are already available and which jobs compete
for admission.

## Golden named-policy inventory

The golden orchestrator builds a marker cohort before Cargo when an explicit
named policy needs membership validation. It lists matching `expected.exit`
files with one POSIX `find` and removes the known suffix in the shell.
[Golden orchestrator](https://github.com/jdevuyst/kio/blob/c2f43327c737bd25c4ddeb94bfc50ebd2bf1ca9a/ci/checks/orchestrators/golden-tests.sh)

The comparison ran the public orchestrator over the same 1,780 Linux golden
cases and stopped at its first Cargo request. Each policy had one warm-up
pair and three alternating measured pairs. Registry checks and named-set
validation ran in both variants.

| Policy | Previous median wall / CPU | Selected cohorts only, median wall / CPU |
| --- | ---: | ---: |
| Default `SAMPLE_IMPL` | 12.52 / 12.57 s | 0.18 / 0.19 s |
| `dyn-load-prime:smoke` | 12.47 / 12.52 s | 0.54 / 0.55 s |

The default produced zero cohort files. An explicit two-policy control
reproduced all 474 direct Prime and 666 dynamic Prime case names byte for
byte. A failing `find` that emitted a partial list propagated its exit status
in both variants. The coverage-policy self-test catches eager inventory before
the stubbed build and exercises named-policy selection and rejection.

In a warm broad run the original inventory command alone took 42.49 seconds
while other jobs were active. Earlier eligibility for Cargo can overlap with
other jobs' compiler requests, so the isolated saving does not predict
whole-gate wall time.

## Go canonical value-view clients

The five invalid clients each compile as an independent package in the same
`go build -p=1 -json` invocation as the positive host. Each rejection must
name its negative source file and match its own expected diagnostic. The
positive executable runs its original assertions. Making the private-payload
probe valid caused the fixture to fail on that probe.
[Canonical value-view host case](../test-data/emissions/go/canonical_value_views/run.sh)

Four alternating warm pairs on Linux with Go 1.27.4 ran the full fixture and
format check through the baseline-aware harness. Each arm used the same Kio
compiler, one Kio admission and a shared, already-warm Go object cache.
Separate calls took a median 3.81 seconds wall and 5.52 seconds CPU. The batch
took 3.86 seconds wall and 5.24 seconds CPU. An earlier four-pair comparison,
before selecting the Python command by platform, measured 4.14 versus 3.60
seconds wall. One independent empty-cache pair at that stage took 7.75 versus
9.87 seconds. These wall measurements show the cost of the fixture depends
on cache state and provide no consistent warm wall-time reduction.

Go admissions fell from six to one in every comparison. In a warm broad run
of the separate-call version, the positive host waited at least 16.9 seconds
for Go admission and the five negative clients waited at least 67.0 more in
total. Queued checks overlap other jobs, so these waits do not measure the
whole-gate saving.

## Corpus baseline selection

The harness joins its package and execution inventories once to select
which cases may vary their backend baseline. Across 1,780 regular
goldens on Linux, four alternating pairs produced identical ordered
policy rows. Median wall time to validate execution modes and select
policies fell from 8.03 seconds to 0.24 seconds, with CPU time falling
from 8.11 seconds to 0.24 seconds. These measurements cover selection
before dispatch. The baseline environment self-test exercises the actual
manifest rewrite, preserved selectors and contribution policy.

## Comparing emitted artifact trees

A round trip checks each emitted regular module with the independent Prime
verifier. The verifier accepts multiple input paths, so the harness submits
them in batches bounded by the platform command-line limit. It then checks
both target trees for symbolic links and uses recursive `diff` to compare
their directory entries and file contents.

On Linux, four interleaved pairs compared the same eight pairs of generated
artifact trees, one per host backend. The trees contained 3–13 files each.
The median time for all eight comparisons fell from 0.427 to 0.060 seconds.
In a separate four-pair measurement, verifying four emitted Kio′ trees
with 1, 4, 7 and 15 modules took 0.158 seconds with one verifier process
per file and 0.088 seconds with batched arguments. Both measurements
exclude compilation. The round-trip self-test checks a changed byte after
a NUL, differing line endings, an extra empty directory, a symbolic link
and failure in one of two verified modules. The smoke package also passed
through both compilation routes on all eight host targets.

## Java runner class cache

Eight regular Java goldens selected by the sampled broad gate ran twice in
opposite orders with direct compilation and with a warm class cache. Each
invocation started a fresh JVM and produced its expected output. A compiler
observer counted every real `javac` launch. The means per case on Linux
with JDK 21 include JDK fingerprinting, class restoration and JVM execution.

| Runner state | Mean wall | Mean CPU | Actual `javac` launches |
| --- | ---: | ---: | ---: |
| Direct, two passes | 1.258 s | 3.940 s | 16 of 16 |
| Cold cache, one pass | 1.509 s | 4.304 s | 8 of 8 |
| Warm cache, two passes | 0.344 s | 0.513 s | 0 of 16 |

An earlier packaging prototype ran the same eight complete goldens, including
Kio compilation and normal per-case checks. Their direct passes took 20.04
and 20.23 seconds wall, a cold pass took 21.26 seconds, and warm passes took
17.09 and 18.73 seconds. All selected baselines, results and invariant
checks matched. The final archive stores only compiled class files.

A sampled broad run had 83 successful ordinary Java runner cases. Repeating
every entry warm at the measured mean would save about 284 process CPU
seconds. The first run with an empty cache still pays compilation and
archiving, and native jobs overlap. Whole-gate wall time depends on which
entries are warm and how they fall on its critical path.

Controls exercised a changed source filename and contents, an invalid
public-class filename twice, a mutable external class path and compiler
argument file, two simultaneous callers for the same key, and a two-package
coexist host. Changed standard input and a nonzero runtime exit were
observed on warm hits. Archive inspection found nested class files
under their original names and excluded staged sources and
an observer marker.

A separate launcher control wrapped the real JDK compiler in a same-named
script that read an argument file. Switching a valid flag to an invalid
flag after the first run exposed a stale successful hit. With the native
launcher check, the second compilation rejected the flag, matching direct
compilation. A scripted archiver was bypassed on both runs. A native JDK
matching `JAVA_HOME` still compiled once and ran the JVM twice.

## Corpus compiler launch overhead

The case-local Kio proxy locates its metadata directly for ordinary
`bin/<compiler>` paths. The scheduler facade resolves its own directory
only when a helper needs it, validates a preconfigured scheduler path in
the current shell, and creates the state directory only when missing.
The facade still checks for closed standard input before any helper can
reuse its descriptor. Both layers invoke the same compiler with the same
native admission policy.

Four interleaved, opposite-order pairs ran the same regular golden's actual
format, manifest query, build and test commands on Linux. Both arms used
the same gate compiler, native scheduler, warm package and toolchain.
The median paired reductions per call were:

| Operation | Samples per arm | Wall saved | CPU saved |
| --- | ---: | ---: | ---: |
| Format check | 128 | 6.91 ms | 7.57 ms |
| Build output plan | 128 | 6.58 ms | 6.80 ms |
| Build | 48 | 25.99 ms | 27.23 ms |
| Test | 48 | 23.18 ms | 24.88 ms |

The passing golden log and case inventories identify 2,733 format calls,
1,999 round-trip manifest queries, at least 1,019 standard builds and 636
standard test commands. Custom scripts and additional round-trip builds
contribute further calls. The per-unit cache clear uses the compiler
directly.

The harness now obtains a check script's basename only when reporting its
failure. The same golden gate made 10,974 case-binary and 8,976 per-impl
checks. Four alternating pairs on the eight real check filenames, repeated
30 times per arm, saved a median 1.425 seconds wall and 1.442 seconds CPU
per 240 successful checks. The relative-path harness self-test exercises
failure labels with spaces at both routing levels.

Two opposite-order pairs ran 24 complete regular goldens, three per host
backend. Every arm matched the original gate's 96 selection, baseline and
result lines, and traced 83 admitted plus 65 unadmitted Kio calls. With
both changes, elapsed time fell from 40.99 to 40.75 seconds and from 42.63
to 41.92 seconds. CPU time fell from 163.57 to 157.28 seconds and from
176.19 to 165.72 seconds. Earlier pairs changing only the proxy and
scheduler took 40.62 versus 47.26 seconds, and 40.88 versus 38.20 seconds.
These complete-case timings include concurrent work and toolchain checks.
They do not establish a whole-gate wall-time reduction.

An execution trace of the original build showed two `dirname` processes
and one `mkdir` ahead of native compiler admission. The revised build
entered the same scheduler once and launched the same compiler. Formatting
eliminated one `dirname` and continued to launch the compiler directly.

## Castle checks in the native runner

The native runner in `ee44907ca` was compared with `ci/run-tests.sh`
on the same checkout. The shell runner received the exact five names
from the native preview. Both used the same prebuilt debug compiler
pair, JavaScript runner and independent Kio′ grammar. Each run kept
the package caches, started a fresh shared typed cache and checked
the sources and warnings of all 101 castles. Only the five selected
programs ran through QuickJS and the direct versus Kio′ comparison.

Run the following with `KIO_BIN`, `KIO_PRIME_BIN` and `KIO_RUNNER`
pointing to the full compiler, reduced compiler and JavaScript runner.

```sh
ci/target/debug/kio-ci test run castles --sample-cases=5 --case-seed=portable --impls=js --no-history --no-live
```

For the shell run, use `--cases-dir=test-data/castles`, `--keep-cache`
and the seven checks from the castle orchestrator. Set
`KIO_PRIME_CHECK_BIN` to the standalone verifier. Pass the following
sorted list via `--impl-case-set-file` and register only `kio@js` with
the same compiler, runner and reduced compiler.

```text
edit_distance_audit
gate_state_machine
inventory_cycle_counter
regex_nfa_determinizer
task_dependency_toposort
```

| Order within the pair | Shell (s) | Rust (s) |
| --- | ---: | ---: |
| Shell first | 109.156 | 100.777 |
| Rust first | 109.078 | 103.211 |
| Shell first | 107.433 | 101.099 |

Elapsed time includes startup and excludes the preview and tool builds.
The median fell by 7.3%. All six runs passed. Counts were checked by name
because the shell reports warning checks separately. This comparison
covers a warm JavaScript castle sample. It gives no estimate for a cold
build, native target compilation or the complete gate.

## Sharing the compiler for documentation and formatting

On ARM64 macOS, compare running the two shell checks in sequence with
selecting both checks in one Rust launcher process. Use one work slot,
one compiler slot and one Cargo build job. Keep the Git index, checkout,
pinned Rust toolchain and build directories unchanged between runs.

```sh
sh ci/checks/orchestrators/builtin-docs.sh
sh ci/checks/orchestrators/fmt-canonical-tree.sh
```

```sh
ci/target/debug/kio-ci test run builtin-docs fmt-canonical-tree --no-history --no-live
```

Warm both paths once, then alternate which path starts each pair.
Measure elapsed time from the first command through the last exit,
including Cargo's warm lookup and copying the executables. Each path
matched the built-in reference, checked 14 canonical files and skipped
five parse failures among the same 19 tracked paths.

| First path in pair | Shell (s) | Rust (s) |
| --- | ---: | ---: |
| Rust | 2.812 | 0.973 |
| Shell | 2.802 | 0.962 |
| Rust | 2.809 | 0.955 |

The median fell from 2.809 to 0.962 seconds (65.8%). The launcher
shares a single build and invokes the formatter directly for each file.
This comparison covers the combined effect on these two warm checks.

## Generated formatter comments

On ARM64 macOS, warm each command once on the same checkout with
one Cargo build job and one compiler slot. Time three pairs in the
order shown. Include the generator, the compiler's seven raw-input
tests, both formatting passes and temporary-file cleanup.

```sh
sh ci/checks/orchestrators/fmt-comment-conservation.sh --count=8 --seed=42
ci/target/debug/kio-ci test run --no-live --no-history fmt-comment-conservation --gen-count=8 --gen-seed=42
```

| First path in pair | Shell (s) | Rust (s) |
| --- | ---: | ---: |
| Shell | 11.680 | 6.658 |
| Rust | 11.079 | 6.674 |
| Shell | 10.928 | 7.136 |

Both checked 68 files from eight programs. The Rust launcher verified
33,893 numbered comments. It inserts and compares the markers in memory
while still running the real formatter on each input. Median wall time
fell from 11.079 to 6.674 seconds (39.8%) for this batch.

## Seeded generated programs

These commands exercise the [generated program check](../ci/README.md#run-generated-programs)
on arm64 macOS with Rust 1.100.1 and eight workers. Both use the repository
generator, the full compiler built with the corpus settings and the same
QuickJS runner.

```sh
sh ci/checks/orchestrators/generative-tests.sh --impls=kio@js --count=24 --seed=2
ci/target/debug/kio-ci test run generative-tests --no-history --impls=js --gen-count=24 --gen-seed=2
```

Warm each path once before alternating the starting order. Time the
whole command including tool preparation and generation. Compare the
case names in each pair. All pairs agreed on 24 Kio′ marker checks,
20 expected rejections and four host programs. One program also checked
the returned integer against the Kio source with `kio test`.

| First path | Shell (s) | Rust (s) |
| --- | ---: | ---: |
| Rust | 13.127 | 9.083 |
| Shell | 12.563 | 9.365 |
| Rust | 14.116 | 9.114 |
| Shell | 13.516 | 9.546 |

The median fell from 13.321 to 9.239 seconds (30.6%). This measures
the complete generated batch on JavaScript. Other backends and
different program mixes can have different costs.

## A mixed run through both CI entry points

On ARM64 macOS, run seven repository checks, compare the builtin
reference, check canonical formatting and run the same batch
of generated programs. Use Rust 1.100.1, eight work slots, one Cargo
build job and warm caches. The shell driver’s SHA-256 was
`59cb76b2c02803ecd23adb4ef5a771adc355784b48ac9b26afe7446a07ab971e`. Leave compiler and runner overrides unset.

```sh
export KIO_CI_SCHEDULE_JOBS=8 CARGO_BUILD_JOBS=1
ci/target/debug/kio-ci test run --no-history --impls=js --gen-count=24 --gen-seed=2 \
  repo-lint/agent-instruction-budget repo-lint/backend-api-stability \
  repo-lint/golden-bucket-exit repo-lint/golden-reference-deps \
  repo-lint/license-check repo-lint/version-check repo-lint/skill-frontmatter \
  builtin-docs fmt-canonical-tree generative-tests
```

The shell entry point has no check selector. In a copy of `ci/all.sh`,
replace only the three discovery lines that populate `script_list`
with the following selection. Keep the script in `ci/` so relative paths
resolve as usual, or use `sh -c` with `ci/all.sh` as the script name.

```sh
for check in agent-instruction-budget backend-api-stability golden-bucket-exit \
  golden-reference-deps license-check version-check skill-frontmatter
do
  printf '%s\n' "$SCRIPT_DIR/checks/repo-lint/$check.sh"
done
for check in builtin-docs fmt-canonical-tree generative-tests
do
  printf '%s\n' "$SCRIPT_DIR/checks/orchestrators/$check.sh"
done
```

Pass `--impls=kio@js --case-seed=27 --impl-seed=27 --gen-count=24 --gen-seed=2`.
Time startup through exit. Warm each path once and discard both warmups.
Check for a successful result for each named task. Compare the generated
case names by outcome. The shell reports the batch as one task, while the
Rust runner lists each generated case separately.

| First path | Shell (s) | Rust (s) |
| --- | ---: | ---: |
| Rust | 28.089 | 10.577 |
| Shell | 28.023 | 9.605 |
| Rust | 27.841 | 9.119 |
| Shell | 27.182 | 10.440 |

Every run passed. Both checked 1,832 golden exit codes, 67 skill
headers and the API stability history of eight backends. They agreed on
14 formatted files and five parse failures. The 24 generated programs
had the same Kio′ marker checks, 20 expected rejections and four
QuickJS executions in every pair. One host case also checked the
observed integer against Kio. No timed run recompiled Kio.

Median elapsed time fell from 27.932 to 10.023 seconds (64.1%).
The shell driver reported 26–27 seconds for the backend history check,
which ran concurrently with the other checks.
The result applies to this mix of checks. It does not estimate the
duration of a complete gate or of a cold build.

### A second workload without the history walk

To test whether the result depends on the backend stability history walk,
repeat the procedure above on ARM64 macOS without that check. Add the
blog, dynamic host, dynamic coverage, emission corpus and handbook checks.
Increase the batch from 24 to 100 programs, keeping seed 2. Use the same
shell driver digest, eight work slots, one Cargo build job and Rust 1.100.1.

```sh
ci/target/debug/kio-ci test run --no-history --impls=js --gen-count=100 --gen-seed=2 \
  repo-lint/agent-instruction-budget repo-lint/blog-lint \
  repo-lint/dyn-load-host-surface repo-lint/dyn-load-prime-coverage \
  repo-lint/emissions-corpus repo-lint/handbook-inventory \
  repo-lint/golden-bucket-exit repo-lint/golden-reference-deps \
  repo-lint/license-check repo-lint/version-check repo-lint/skill-frontmatter \
  builtin-docs fmt-canonical-tree generative-tests
```

For the shell run, use those eleven repository checks in the first
selection loop and the same three orchestrators as before. Pass
`--impls=kio@js --case-seed=27 --impl-seed=27 --gen-count=100 --gen-seed=2`.
Discard the warmups and exclude compiler rebuilds.

| First path | Shell (s) | Rust (s) |
| --- | ---: | ---: |
| Rust | 50.068 | 22.325 |
| Shell | 49.822 | 23.196 |
| Rust | 47.789 | 21.940 |
| Shell | 49.775 | 22.485 |

All fourteen groups passed in each run. The two paths agreed on the
100 Kio′ marker checks and the names of all 82 expected rejections and
18 QuickJS executions. Both found 14 canonical sources and skipped five
that did not parse. The Rust handbook check still invoked the Python
inventory and its controls during this comparison. Median elapsed time
fell from 49.798 to 22.405 seconds (55.0%). This workload measures a
single host alongside repository checks. Full matrix performance and
hosted job duration need separate measurements.

### Warning reports in scripted cases

On ARM64 macOS, compare the Python and Rust warning consumers with the
same `KIO_BIN` and `KIO_PRIME_BIN` executables. Retain both launchers before removing the Python
consumer. From the checkout, pass each launcher these arguments.

```sh
"$launcher" test run --jobs=2 --no-history --impls=js,java --impl-version=upper --impl-seed=27 \
  goldens/00_success/build_skip_unsupported_present \
  goldens/00_success/build_skip_unsupported_only \
  goldens/00_success/check_sealed_signature_warning \
  goldens/00_success/sig_build_staleness_warning \
  goldens/00_success/dep_contract_projection \
  goldens/00_success/typecheck_intrinsics \
  goldens/00_success/typecheck_newtype_member_top_level_names \
  goldens/80_sig_unrecorded_break \
  goldens/00_success/build_native_name_advisory
```

The plans matched byte for byte. After one warmup per launcher, all
nine check names and verdicts matched in each pair. Runner elapsed
times exclude preview. The Rust path checks the reports in the existing
worker and compiler proxy processes. It starts no Python interpreter.

| First consumer | Python (s) | Rust (s) |
| --- | ---: | ---: |
| Rust | 3.46 | 2.46 |
| Python | 3.04 | 2.99 |
| Rust | 3.05 | 2.45 |
| Python | 3.02 | 2.82 |

Median elapsed time fell from 3.045 to 2.640 seconds (13.3%) for these
cases. This sample does not measure host compilation across the corpus.

## Reuse between native runner invocations

On ARM64 macOS, run the same smoke program twice in separate processes
with a single existing compiler, a fresh suite directory and an executable
observer. The observer appends the compiler name to a log before executing
the original argument vector. Start a new log for each invocation.

```sh
kio-ci test run --jobs=2 --compiler-jobs=1 --no-history --all-impls \
  --cache-base="$store" --impls=rust@1.100.1,go@1.27.5,java@21.0.13.1,haskell@9.10.3,swift@6.4 \
  goldens/00_success/exec_smoke
```

Set `KIO_BIN` to the same compiler and
`KIO_DEBUG_TEST_RUNNER_COMPILER_OBSERVER` to the observer. All five hosts
passed both times. The runner reported 25.51 s with eight observed
compiler commands on the empty store and 3.49 s with none on the second
run. The first pass observed two invocations each of rustc, Cabal and
swiftc and one each of go and javac. Repeating just the Rust case, then
switching to `exec_hello_world` and back to `exec_smoke`, produced zero,
two and zero compiler calls. These measurements demonstrate reuse on
one fixture. They do not estimate whole-suite throughput.

## Dynamic loader memory

The ARM64 Linux matrix at `e2a3dec73` ran the 41 `DYN_LOAD_HOST`
goldens and the loader POC on eight hosts. Two GHC processes were
killed under memory pressure. Both checks passed in isolation, with
sampled peaks of 5,709 and 7,755 MiB. For the 40 successful Haskell
checks in the matrix the median was 5,516 MiB and the 90th percentile
was 5,767 MiB. For the other seven hosts, each with 42 successes,
the medians ranged from 1,867 to 1,937 MiB and the 90th percentiles
from 1,962 to 1,971 MiB.

Two native ARM64 macOS runs with one sampled host per case had
medians of 1,254 and 1,093 MiB across 42 jobs each. Heap growth,
shared pages, swap, cache hits and missed samples can all affect
these observations. They guide overlap on a cold start. They do
not establish minimum RAM requirements.

For hosts other than Haskell, the 90th percentiles were 1,971 MiB
on Linux and 1,388 and 1,421 MiB on macOS. Give each machine
equal weight and round up to the next 256 MiB for the initial
1,792 MiB reservation. Use 6 GiB for Haskell. Only Linux supplied
a large sample of GHC invocations, including two failures under
pressure. The ten successful Mac observations had peaks below
1,500 MiB, so check cache state when comparing GHC builds.

To repeat the comparison, retain `--scheduler-stats --keep-logs`,
select the host jobs by marker and the dynamic loader role in
`test-data/meta/poc.tsv`, and exclude source checks. Group successful
`TIMING` rows with samples by machine and host. Compare with isolated
runs when a host struggles under contention.

The queue test `loader_admission_uses_capacity_in_both_launch_orders`
uses a controlled reading of 4,905 MiB total and 4,000 MiB available.
In the original queue, four unmeasured jobs could all start within
one second even with high-memory hints. With initial reservations a
Haskell loader runs alone at that capacity, while a JavaScript loader
can overlap smaller work. A 24 GiB machine with 20 GiB available
admits two Haskell loaders together.

On macOS a focused run with two JavaScript loader checks, a small
program, their source checks and the two loader inventory checks
passed all eight checks with history disabled in both trials.
With a 2 GiB estimate the second loader waited 69 seconds. The checks
took 197 seconds excluding preparation. At 1,792 MiB the loaders
started together and checks took 156 seconds. No pressure was reported
in 39 and 31 readings respectively. These two runs illustrate admission
on one machine. They do not predict full matrix timing.
