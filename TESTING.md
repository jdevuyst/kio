# Testing strategy

Strategy and decision tree for tests in the Kio repo. For *how* to run the harness and what files a test case contains, see [`test-data/README.md`](test-data/README.md). For exit-code categories asserted by tests, see [`specs/exit-codes.md`](specs/exit-codes.md).

## Philosophy

**Cross-implementation by default.** Every language, diagnostic, runtime, or public-API test that can be expressed through a fixed independent runner protocol is a golden run through the cross-implementation harness, not an in-tree Rust test or a backend-specific artifact script. The runner uses only the documented public host interface, so its native compile/load/run is the default ABI oracle. The harness asserts observable behavior (exit code, stdout, and the case's stderr policy) and exit-code *category* per [`specs/exit-codes.md`](specs/exit-codes.md), not message text. A backend-specific public-host fact that the ordinary runner cannot naturally and independently demonstrate, or a durable output-layout fact, lives in the emissions corpus; private implementation invariants live in unit or mutation tests. A negative public-CLI golden that pins a category must isolate that defect rather than rely on precedence among multiple independent errors.

**Multiple layers, each catching what the layer above can't.** The layers below exist for redundancy. Passing one isn't a substitute for passing the others — a Rust unit test that exercises the typer's internal invariant is not a replacement for a golden that pins observable behavior, and vice versa.

Implementation arguments and measurements live in [`evidence/`](evidence/README.md).
They complement executable tests, not replace them.

## Testing and verification at a glance

If two handlers have the same type, swapping them can leave a program
that still compiles. A test can catch the swap by giving each handler a
different result and checking which one the program returns. The
[argument for translating a match](verification/lean/KioSurface/Backend.md#recovering-and-emitting-a-match)
explains why the compiler should preserve the order for every match it
recognizes.

| What we check | How we check it | Where the evidence stops |
| --- | --- | --- |
| Compiler and tool behavior | [Golden tests](#test-layers) compare results and diagnostics with recorded expectations. Tests for the CLI, language server and REPL also exercise edits and queries. | An expected exit code can confirm that Kio rejected a program. Checking which argument Kio underlined requires a separate assertion. |
| Generated code | Independent host programs use the public API. [Emission tests](test-data/emissions/README.md) cover details specific to one backend. Larger programs in the [castle corpus](test-data/castles/) exercise features together. | A successful build checks the interface. Calling it also tests the behavior on the selected hosts. |
| Translation through Kio′ | We compare generated files from both compilation routes, check emitted modules with an [independent parser](ci/infra/kio-prime-check-rs/), test Kio′ inputs with the [strict frontend](#checking-the-kio-frontend) and [run selected packages through the loader](#checking-the-dynamic-loader). | Comparing files can catch a difference even when the program prints the right answer. Both routes can still share a bug. |
| Compiler internals and performance | Rust tests inspect intermediate results and count operations. [Measurements](evidence/README.md) record the workloads and costs behind performance decisions. | A bound on repeated work can catch a slowdown without a stopwatch. It gives no elapsed-time guarantee on another machine. |
| Language and implementation guarantees | The [proof index](PROOFS.md) records the claims and assumptions. [Proof checks](#proof-checks) run Lean and Verus and compare the Lean model with both compilers. | A theorem covers every input satisfying its hypotheses. Applying a theorem about a model to the compiler also requires showing that the implementation follows the model. |

The [regular gate](ci/README.md) runs handwritten and generated cases
and normally selects one applicable backend per case. The full backend
matrix exercises every applicable backend for each selected case.
[Case selection](#case-coverage) is independent of backend selection. On Linux and macOS the gate includes
proof checks. An audit reviews the proof obligations and reuses results
that still cover the code, assumptions and tools under review.

[Additional reports](ci/README.md#check-the-optional-reports) help us find
gaps in the tests. A standard audit reviews existing results. A thorough
audit plans fresh lexer and parser fuzzing, a comparison of coverage
with and without generated programs and a check of which parts of the
normalizer the tests reach. An extreme audit also budgets time for mutation testing.
We deliberately change the compiler and run the tests again. If the tests
still pass, the change may be harmless or a test may need a stronger
assertion. The audit records which reports ran and any limits on the results.

## Deterministic tests

Tests must not be flaky. Ordinary correctness assertions must not depend on
CPU speed, wall-clock or CPU-time thresholds, scheduler luck, or fixed sleeps
used as evidence that another task has progressed. Synchronize concurrent
tests with explicit events, barriers, or observable state. Test time-dependent
logic with controlled clocks where practical. Seed randomized tests and retain
the seed needed to reproduce a failure.

Generous bounded waits remain appropriate as hang safeguards, not speed
assertions; a deadline failure needs diagnosis rather than retries until green.
Keep performance measurements separate from ordinary pass/fail checks. Guard
optimizations with deterministic operation counts, sharing/shape invariants,
or semantic assertions at the appropriate test layer.

Dedicated combinatorial-blowup regressions may bound resource use when that is
their explicit subject. Prefer deterministic work or size bounds; any timing
backstop needs generous headroom and a documented justification, not a narrow
machine-specific speed target. See [stress and semantic coverage](#stress-and-semantic-coverage).

## Test layers

Listed most-specific to most-general. Each says what it catches, what it doesn't, and where to run it.

- **Rust unit tests in `kio-rs/`** — `kio-ci exec cargo test --manifest-path kio-rs/Cargo.toml`. Internal invariants of the typer, parser, resolve, desugar, DNF, and elaborator passes. Useful for cases where a public-CLI test would be cumbersome to set up (e.g. property tests on type ASTs via `proptest`). Live next to the code they exercise.
- **Hand-written goldens under `test-data/goldens/<NN_category>/`** — `kio-ci test run goldens`. Pin specific observable behavior across implementations. Bucketed by exit-code category: `00_success`, `02_cli_error`, `11_parse_error`, `12_import_error`, `12_use_error`, `13_name_resolution_error`, `14_type_error`, `15_macro_error`, `16_totality_error`, `20_bridge_error`, `30_dependency_error`, `40_build_error`, `50_test_failure`, `60_fmt_check`, `80_*` / `81_*` / `82_*` (the `kio sig status` CI-gate tier: 80 unrecorded-incompatibility, 81 stale-but-compatible, 82 recorded-unsealed-break), and `90_runtime_exit` (built-and-run cases whose `expected.exit` is the program's own runtime code, not a compiler category — see [`specs/exit-codes.md`](specs/exit-codes.md) § Runtime exit codes). The bucket asserts the case's expected exit category — message text is not part of the assertion — so a negative public-CLI case contains no unrelated independent error that could validly determine another exit code.
- **Backend emission cases under `test-data/emissions/<backend>/<case>/`** — `kio-ci test run emissions`. One-backend, success-only evidence for either a public generated-host fact that the ordinary fixed runner cannot naturally and independently demonstrate (`HOST_INTERFACE`: a host independently determined from the backend spec compiles and runs against the artifact) or a durable specified/measured artifact fact (`ARTIFACT_SHAPE`). Every case carries exactly one marker. A case that merely duplicates a runner-proven API contract is misplaced. This corpus is not a home for private compiler invariants or incidental generated text, and it supplements rather than satisfies cross-implementation runtime coverage. See the [public golden/emission boundary](test-data/emissions/README.md#boundary-with-goldens-and-kio). Contract: [`test-data/emissions/README.md`](test-data/emissions/README.md).
- **Generative tests via `ci/infra/kio-gen-rs/`** — `kio-ci test run generative-tests`. Seeded Kio test cases driven through the full pipeline. Catches integration regressions hand-written goldens miss. Failures get hand-promoted into goldens via the seed printed on every run.

  For a valid generated function returning `I32`, `run.observe` names the
  fixed runner protocol. The program calls the function with generated
  arguments and prints its result after any control trace. The harness
  checks the trace against `expected.stdout` and validates the final integer.
  In a disposable source copy it adds an `equiv` comparing the same closed
  call with the observed literal. The full CLI's `kio test` checks this
  claim and any existing laws by reduction. Host arithmetic stays opaque.
  Core cases keep `IS_KIO_PRIME` for the source grammar check and
  `SKIP_KIO_PRIME_RUN` for the surface test command. Configured Kio′
  artifact checks still apply.

  Only generated cases accept `run.observe`. When promoting a failure,
  preserve the observation in a supported golden execution mode. See the
  [successful comparison](test-data/goldens/00_success/generated_runtime_equiv/run.sh)
  and the [deliberately wrong result](test-data/goldens/50_test_failure/generated_runtime_equiv/run.sh).
- **Castles under `test-data/castles/`** — `kio-ci test run castles`. Larger composed Kio programs (algorithms, toy games, parsers, simulations, puzzle solvers) run end to end through the standard `run.args` runner path. Success-only: every castle exits `0`. Castles are the integration layer — realistic composition that catches regressions both minimized goldens and generated Kio' programs miss, because no minimized golden or random Kio' program assembles the same combination of features a hand-written small program does. The orchestrator samples by default (printing the effective seed and the selected castle names so any failure reproduces; `--all-cases` runs the whole corpus — see § Case coverage). A castle that exposes a Kio bug keeps its natural source shape; the bug is fixed in the same change and pinned by a focused regression golden under `test-data/goldens/`. See [`test-data/castles/README.md`](test-data/castles/README.md) for the corpus contract.
- **Contributed cases under `test-data/contrib/`** — [`kio-ci test run contrib`](ci/README.md#check-contributed-examples). The external-contribution lane ([`CONTRIBUTING.md`](CONTRIBUTING.md) § Contribute an example program or library): small, self-contained cases, each in a flat directory `<github-username>-<issue#>` named after its contributor (only that contributor may open follow-up PRs against it). A case is one of three shapes — an example **program** (`run.args`), a **library** (`run.test-only` with at least one `equiv` law and its expected report), or a **bug reproducer** marked `KNOWN_FAILING` (expected to fail: the run prints a `warn` line and the gate stays green, and a stale marker — a case that starts passing — fails so it gets cleaned up). A `run.sh` case is also allowed but runs on a PR only after a maintainer applies the `test-contrib` label. The orchestrator samples which cases build and run (`--all-cases` runs the whole corpus — see § Case coverage), because the lane grows from outside the repo without bound and is the regression net for nothing: a contrib case that exposes a bug is pinned by a focused golden. A `KNOWN_FAILING` reproducer is never sampled out, so the stale-marker gate below always runs. A maintainer-owned `example-0` keeps the harness exercised when no contribution is open. The corpus contract is deliberately relaxed relative to goldens / POCs / castles (natural Kio a user would write; see [`test-data/contrib/README.md`](test-data/contrib/README.md)); the orchestrator validates the *structural* contract mechanically (naming, layout, required files, file allowlist), while the quality bar is a matter for review. When a maintainer fixes the bug a `KNOWN_FAILING` case reproduces, they remove the marker and pin the fix with a focused regression golden under `test-data/goldens/`.
- **The Kio' verifier (`ci/infra/kio-prime-check-rs/`).** Independent recursive-descent parser for [`specs/prime.md`](specs/prime.md) § Grammar. Used as an oracle against `kio-rs`'s emitted Kio' (kio-prime round-trip check) and against the `IS_KIO_PRIME` biconditional on every case. The redundancy is the point — bugs in the main parser don't propagate to the verifier.
- **The `dyn_load_prime` interpreter differential (`kio-ci test run dyn-load-prime`)** exercises goldens marked `DYN_LOAD_PRIME`. A marked golden is built with `kio build kio-prime` and the **whole** emitted image tree — every module, host module, and the `.pkg.kio` manifest — is fed to `load_package_fuel` and run by its `prime_eval` CEK interpreter under QuickJS (`kio-test-runner-dyn-load-prime`), asserting stdout and exit agree with compile-and-run. Where the verifier is a *syntactic* oracle over emitted grammar, this is a *semantic* one: a Kio-authored interpreter and the compiled backends must agree on every marked program. The dyn runner resolves the same exact `RunnerProtocol` as the backend runners and projects that contract into the Kio driver. `compile-only` stops after loading; loading checks structural, import, host-contract, and export-contract edges but trusts function-body typing. `construct-only` instantiates the exact empty-host package without invoking an export. Every main protocol instantiates its selected exact host contract and invokes `main` in its exact declaring module through the loaded surface; supported export protocols instantiate the same way and drive their fixed surface scripts. Before evaluation, the driver compares the image's complete runtime host-function seed inventory with the selected protocol by exact descriptor and value-group shape; `instantiate_fuel` additionally checks retained bridge host types and functions against the adapter. The guest's host calls then flow through canonical capability bodies, while driver-local callback descriptors remain isolated implementation details for callback-valued scripts and host results. At runtime, `make_lit` receives the image's exact `Host_type`, resolves its qualified identity against the selected protocol, and uses that exact host type's `HostTypeFixture`; conditionals pass the exact host type and opaque scalar to `test_bool`, leaving interpretation to the host capability rather than a role lookup. The marker is **derived, not curated**: a `00_success` case is eligible when it runs the standard `run.args` path with expected exit `0`, has a root manifest build block, and selects a protocol with a complete dyn-load-prime adapter. An eligible case carries the marker plus a `target kio-prime` block. `repo-lint/dyn-load-prime-coverage` consumes the shared protocol registry's canonical support classification and rejects marker/build-target drift; exact entry, descriptor, group, and host-contract compatibility remain runtime questions rather than a second parser or typechecker. The rare eligible case the differential genuinely must not run carries `SKIP_DYN_LOAD_PRIME` instead, whose file content must state the reason (the lint rejects an empty one). Like the verifier bucket, it is single-impl and never trimmed by `--sample-impls`.
- **Per-backend test runners (`ci/infra/kio-test-runner-rs/`).** One bin per executable backend — `kio-test-runner-js` evaluates emitted ES modules under rquickjs (Rust bindings around the QuickJS C engine), `kio-test-runner-ts` runs the TypeScript backend's byte-identical `<pkg>.js` through that same JS engine, `kio-test-runner-python` imports emitted Python modules with a synthesized host object, `kio-test-runner-java` compiles the emitted typed Java facade with a synthesized typed `Driver.java`, `kio-test-runner-rust` runs the emitted Rust crate via direct `rustc` invocations, and `kio-test-runner-{go,swift,haskell}` compile and run the emitted package with a synthesized driver. The runner is per *backend*, not per compiler: a runner doesn't know which compiler produced its artifact. The launcher selects a runner for the target. Custom scripts use `KIO_RUNNER` and `KIO_TARGET`. The Kio′ comparison uses the strict `kio-prime` frontend. Golden-owned code passes generated host artifacts to these fixed protocols opaquely; a backend-specific host fact belongs in `test-data/emissions/` only when the ordinary runner cannot naturally and independently demonstrate it. The bins share a `TestRunner` trait and structured protocol/rendering helpers in files under `src/shared/`, included into each bin via `#[path]` (no lib facade) — see [`test-data/README.md`](test-data/README.md) and [`ci/infra/kio-test-runner-rs/README.md`](ci/infra/kio-test-runner-rs/README.md) for the layout.
- **Per-case checks** cover invariants the expected output cannot show. Lint checks formatting, dependency contents and Kio′ markers as applicable. Use `SKIP_KIO_FMT_CHECK` only for deliberately noncanonical input. The round-trip check compares file paths and bytes from direct compilation with those from emitting Kio′ and compiling it with `kio-prime`. The independent verifier checks the emitted Kio′ modules. Check the selected steps with `kio-ci test preview`.

  The round-trip check bypasses Kio caches. For successful cases it
  requests the direct and Kio′ targets in one build. A failure of that
  combined build for a required comparison fails the check. For a
  conditional comparison the runner can retry the targets separately
  to distinguish a rejected direct build from a broken combined build.

  Choose one way to run the case from the
  [case format](test-data/README.md). Put the purpose of the case and any
  rationale for the expected result in [`case.txt`](test-data/README.md#where-case-commentary-goes).
  Keep machine-readable script headers and comments about individual steps
  in `run.sh`. For a plain `kio doc check` use an empty `run.doc-check` at
  the documentation case root. The generator uses `run.observe` for its
  integer comparisons.

  For a package check, put the package file in `workdir/`, its modules
  in `workdir/src/` and an empty `run.check-only` at the case root.
  To check loose files, name them explicitly in `run.sh`.
  The harness runs `run.check-only` once per selected compiler,
  independently of the number of targets and their baselines. Each input keeps
  its exit, diagnostic and warning expectations. A trusted golden script can
  declare `# ROUTING: case-binary` for target-independent setup and assertions.
  Case sampling selects these bodies. Source invariants and warning checks
  continue for narrowed-out cases. Independent target verifiers retain their
  own eligibility, and the direct Prime phase keeps its marker selection.
  Use an execution mode that invokes `kio test` for reachable equivalence laws.

  For a library’s laws, use `run.test-only`. CI runs `kio test` once and compares its report with `expected.stdout`. No build target is needed. For a program, `run.args` runs `kio test` before building and executing it, unless the case is marked `IS_KIO_PRIME` and has no laws.

  Use [`COMPARE_KIO_PRIME`](test-data/README.md#compare-compilation-routes) when a regression depends on the two compilation routes producing identical files. Use it alone or alongside `run.args`.

  A `run.sh` case opts out of the harness-owned path entirely (it runs its own `kio dep fetch` / `kio check` / `kio test` as its subject requires; a dependency-bearing case regenerates its committed tree with `kio dep fetch` before the run, and a few git-dependency cases assemble and fetch a dependency at run time), so a `run.sh` golden whose package can declare `equiv` **must invoke `kio test` itself wherever discharge is reachable**. The regular golden harness checks for a completed `kio test` in the case package when a custom script has a source file declaring `equiv`. It exempts cases whose `expected.exit` is a pre-discharge error (parse / type / elaborator / dependency / …) where `kio test` cannot reach discharge. The `audit-corpus` skill checks that selectors and staged sources exercise the intended laws. The POC and castle corpora carry the same obligation through their own `kio test` lines (`audit-corpus` §§ POC 6, Castle 7).
- **Highlight corpus (`test-data/highlight-corpus/`)** — `kio-ci test run highlight-agreement` runs `kio debug tokens` once for each fixture’s `source.kio`. It compares the exact output bytes with `expected.tokens.json` and compares those compiler tokens with the Tree-sitter and TextMate tokenizations. Use `kio-ci test snapshots highlight-tokens <filter>` for a focused snapshot diff or add `-u` to update it. Positive classifications match `kio debug tokens`; provider-dependent bracket runs and bracket-led call arguments may remain silent under an exact aggregate span because those grammars do not have the compiler's selected operator scope.

## Stress and semantic coverage

Keep routine semantic checks small; use larger workloads when depth or volume
is itself the subject, such as exposing a host-stack overflow. These are
different coverage claims: a compact case can check execution semantics without
proving deep-stack safety.

A stress case may use `SKIP_DYN_LOAD_PRIME` when interpreting its large workload
is prohibitively expensive. This excludes only the additional interpreter
differential, not its applicable backend runs or Prime validation. Before using
the exception:

- Establish the cost with bounded measurements and investigate unexpected
  failures or scaling. A timeout alone does not establish that the interpreter
  is correct; do not use a cost exclusion to conceal incorrect results, crashes,
  or an identified interpreter defect.
- Retain focused dynamic coverage of the same semantic shapes at practical
  sizes. Existing cases may supply it; otherwise add a compact companion. Keep
  the original stress coverage on applicable backends, including its causal
  regression evidence. Do not claim the compact case proves the excluded depth.
- Replace `DYN_LOAD_PRIME` with a nonempty `SKIP_DYN_LOAD_PRIME` explaining the
  stress workload and its excessive interpretation cost, and identifying the
  retained dynamic semantic cases. Preserve diagnostic measurements in the
  validation record; the marker's explanation must be portable.

Prefer shared source with different inputs over independently maintained copies
of a program. Use existing fixture and dependency mechanisms where practical;
the split does not require a new runner or a different JavaScript engine.
Reassess an exclusion when the workload or interpreter changes materially.

## Cross-implementation discipline

Use shared cases to check the same behavior across compilers and host languages.

- **More than one implementation of Kio exists** — `kio` and `kio-prime` — and the harness treats the implementation list as open. Tests need to assert behavior that's implementation-agnostic.
- **Message text is not portable.** Two implementations producing parse errors will phrase them differently; only [`specs/exit-codes.md`](specs/exit-codes.md) categories are part of the contract. Cases carry `expected.stderr.grep` only for stable stderr subject facts: one POSIX ERE per line, every regex must match somewhere in actual stderr while allowing extra warnings or notes. When no stable stderr fact beyond the exit category matters, prefer `expected.stderr.ignore`; the bucket plus `expected.exit` already assert the category. Exact `expected.stderr` is rare and reserved for whole-stream contracts where extra stderr would itself be a regression. The three stderr policy files are mutually exclusive: see [`test-data/README.md`](test-data/README.md) § Golden test case layout.
- **Adding a new implementation** requires a [catalog entry](ci/src/toolchain/catalog.rs), generation coverage, pinned tool environments and an independent runner. Exercise the new backend with existing applicable goldens and generated programs. Keep expectations common to every implementation.
- **A golden runs on every applicable implementation/backend.** A case's `build { ... }` block declares every target that can express the language/runtime behavior; the harness skips an impl whose target the block does not name. A golden is never made single-backend merely so its `run.sh` can inspect emitted host files — that subject belongs in `test-data/emissions/<backend>/`. Golden-owned code may only give an opaque artifact directory to a fixed runner protocol. The direct-artifact exception is Kio': it is a specified backend-neutral phase representation, so a case may read or assemble Kio' when that representation or `dyn_load_prime` is the subject; generic harness-owned phase checks such as the Kio' round trip remain valid. A target-independent compiler, debug-instrumentation, or CLI case may use one routing target solely to reach the shared compiler phase it observes; it makes no backend claim only when it neither consumes the generated artifact nor asserts backend behavior. Omitting an applicable target to dodge an emitter gap is forbidden; leave the failing language/runtime golden in place and fix the emitter.

This split prevents tautological backend tests. `HOST_INTERFACE` emission cases compile host code determined independently from the public backend spec; the narrow mechanically-wide exception in the corpus contract may generate repeated host source solely from fixed checked-in parameters, never from emitted output. `ARTIFACT_SHAPE` cases assert only durable specified or recorded-measurement facts. Exact private helper names and no-filesystem invariants stay in unit/mutation tests, and incidental private assertions are deleted rather than migrated.

An unknown build-target diagnostic uses `UNKNOWN_BUILD_TARGET` to route its
custom `run.sh` independently of the intentionally invalid target name. It
requires expected exit 40 and at least one declared target. Normal target
eligibility remains unchanged for unmarked cases; implementation and case
sampling still apply to marked cases. These rows assert a compiler diagnostic,
not emitted host behavior. See the [marker contract](test-data/README.md#golden-test-case-layout-test-datagoldens).

## Corpus and expected-output maintenance

Loader cases that feed generated Kio′ to the host over standard input
can run `"$KIO_ENCODE_PRIME" "$guestwork/out/kio-prime"`. The harness
provides this command. It writes a pair of JSON strings per `.kio` file,
one line each for the relative path and file contents. Paths use `/` and
sort in ASCII order. Empty trees and non-ASCII names or contents fail.
The matching Kio reader lives in `test-data/fixtures/dyn-load-prime/`.

The golden, emission, POC, castle and contributed corpora require clean compiler
warnings on authored inputs, including hand-written Kio′ and source assembled
by test scripts. Recompiling unchanged compiler-emitted Kio′ checks its
operational warnings, validates the artifact, and runs the applicable output
comparisons. Unused declarations in that artifact can arise from lowering.
The harness checks the diagnostics from the package operations a case actually runs. A case that exercises a warning keeps its original assertions
and records the exact source locations and reason in `expected.warnings.json`.
Declaration warnings include the declaration name, since compact nominal
members can share a source location.
For example, the scoped-member diagnostic case checks a constructor and a
projector independently. New, missing and shifted diagnostics fail the case.
Expectations use the package name. When a case contains distinct versions
of a package, qualify the name with its case-relative source directory
(for example, `library/unsealed/contract`). A Prime case may inspect a dependency
contract without accepting its full-language source. A scoped fixture can give
the expected `prime_parse_error` for that independent source check. The full
compiler must still exercise its exact source diagnostics.
When an operational warning depends on the arguments, `operations` can name
the exact invocation, such as `build --skip-unsupported-targets`. The harness
checks that each selected case ran every invocation listed there. When case
sampling skips its implementation runs, the harness still checks the tracked
source packages and every compiler invocation it observes. If only the case
script creates the package that produces a source warning, set
`"created_by_script": true` on that package’s expectation. A selected
case must produce those warnings as well. If a case edits a package between
invocations of the same command, list its distinct operational warning sets
(including `{}` for silence). Every listed outcome must occur. The case itself checks which edit triggers each outcome.
Runtime exit codes are checked separately.

Changing how a test demonstrates behavior is different from changing the
behavior it protects. Before implementing a breaking change to accepted or
rejected programs, behavior, or public host/tool contracts, present its concrete
impact and alternatives and obtain explicit approval. Do not migrate source,
add annotations, weaken assertions or refresh expectations to conceal an
unapproved break. An approved break may carry an explicitly scoped migration;
passing the migrated corpus is evidence, not approval of the break.

Behavior-preserving cleanups may modernize examples without freezing the whole
corpus, but retain focused coverage of older forms that remain supported.
Preserve each case's subject and applicable coverage, including bug reproducers;
an unchanged runtime result alone does not prove that an annotation or rewrite
preserved the inference or syntax behavior the original source exercised.

A golden records test evidence; it does not turn every printed word into a
compatibility promise. Human-readable `stderr` wording and layout, and their
expectations, may change without separate approval when the diagnostic category,
meaning and useful information remain intact, even if the test also checks a
specific exit code. This is not permission to remove useful context or relax
explicitly contracted output or machine-readable formats. Apply the
[structured-content versus rendered-text distinction](specs/diagnostics.md#two-layers-structured-content-vs-rendered-text)
and keep the test's semantic assertions intact.

## Decision tree — "I want to test X. Where does it go?"

- **New surface form** (e.g., a new sugar form, a new keyword) — golden under `test-data/goldens/00_success/` exercising the form end-to-end; cargo test if a typer/parser internal invariant warrants direct coverage; consider whether the generative-test mutator should learn the form.
- **New error category** — add the exit-code spec entry in [`specs/exit-codes.md`](specs/exit-codes.md) first, then a golden under the matching `<NN_>` bucket asserting the category fires.
- **Codegen change with language/runtime consequences** — golden(s) under `test-data/goldens/00_success/` checking run output and exit status through fixed runner protocols. Malformed host code surfaces when the runner loads/compiles the opaque artifact; the Kio' phase-path differential remains a generic harness-owned check.
- **Generated host interface or ABI contract** — first express it as a fixed runner protocol and a cross-implementation golden; the runner's ordinary native compile/load/run is the default public-API oracle. Use one `HOST_INTERFACE` case under `test-data/emissions/<backend>/<case>/` only when a backend-specific host operation or negative/source-level relationship cannot be demonstrated naturally and independently by that runner. Mechanically-wide host source may be generated only from fixed checked-in parameters under the corpus contract.
- **Generated filesystem contract** — use one `ARTIFACT_SHAPE` case under `test-data/emissions/<backend>/<case>/` only for a durable spec fact or a portable proxy backed by a recorded measurement. Use neither corpus for exact private helper spellings or no-filesystem compiler invariants; cover those in unit/mutation tests, and delete incidental private assertions.
- **FFI runtime behavior** — cross-backend golden(s) under `test-data/goldens/00_success/` named `ffi_*`, with `run.args` carrying `--protocol` and the protocol name as whitespace-separated arguments. Coexistence cases use `run.sh` to supply both package directories to the runner. Protocols live in `ci/infra/kio-test-runner-rs/README.md` and `src/shared/protocol.rs`; add the protocol implementation, README table row, and per-backend runner support in the same change. Keep `workdir/` Kio-only; the protocol owns host-language-native host / bridge driving. `run.args` cases use the standard harness path: run `kio test` first unless `IS_KIO_PRIME` is present, build `workdir` for `$KIO_TARGET`, then invoke `$KIO_RUNNER` with the listed args followed by `out/$KIO_TARGET`. When selected, the comparison of generated files follows a successful runner check. `$KIO_RUNNER` is the single corpus-facing runner handle: its harness-owned proxy injects the package name only for one discoverable package in a regular, non-symlink top-level manifest and only when the invocation has no explicit split or `=` `--package-name`; other custom scripts pass ordered descriptors through that same handle. A case with a configured target namespace records the portable harness argument `--artifact-namespace <target-id>=<namespace>`; the launcher selects the current target's value and gives the runner a target-local ordered artifact descriptor. The fixed runner is the default host-source usability proof; only a backend-specific relationship it cannot naturally and independently demonstrate receives separate `HOST_INTERFACE` evidence, never case-specific protocol adaptation.
- **Package coexistence** — two complementary goldens drive the `coexist`
  protocol. `test-data/goldens/00_success/ffi_two_packages_coexist/` contains
  **two** sibling packages with the same module paths, exports, host functions
  and shapes. The first package also claims the Haskell runner's preferred
  helper name to exercise the runner's own disambiguation.
  `test-data/goldens/00_success/ffi_same_package_namespaces_coexist/` uses one
  manifest and one source tree, with two named targets per backend. Native
  distinctions include Go module paths and configured code namespaces.
  The JS and TS runners use distinct QuickJS loader names for two separate
  output files. Its custom `run.sh` runs `kio test`
  once and builds both names together, repeating the build against the cache.
  The two-package witness tests and builds each package separately. Both give the
  runner two ordered artifact descriptors (`--package-name`, an optional
  target-local `--artifact-namespace`, and the matching positional output
  directory). The runner hosts both artifacts in one host program and
  interleaves calls into them, jointly exercising namespace-derived symbol
  coexistence ([`specs/backends/README.md` § The package facade](specs/backends/README.md#the-package-facade)
  § Coexistence) and instance isolation (§ 4 there). Extending the property to
  a new backend means implementing the `coexist` protocol and adding that
  backend's target to both sides of both goldens.

  Native package-manager identity needs evidence from a client that declares
  both artifacts as dependencies. For example, the JS and TS native package
  emissions use npm dependency names, and the Python native package emission
  installs two wheel distributions and imports their documented names.

  For named-target custom cases, implementation rows and `KIO_TARGET` still
  identify the **backend**, not a manifest target name. The case script selects
  its explicit names (for example `"$KIO_TARGET-a"` and `"$KIO_TARGET-b"`) and
  passes the configured output directories to the runner. Harness applicability
  reads the backend from either target-header form. Standard `run.args` cases
  retain their conventional backend-named target and `out/$KIO_TARGET` layout.
- **Spec change** — check whether existing buckets cover the new spec rule. If not, add coverage in the bucket whose exit code the new rule would produce. A spec change without a corresponding test is a contract assertion without enforcement.
- **Refactor (no behavior change)** — no new test. Existing tests guard against regressions. The PR description should call out which tests gave confidence the refactor is behavior-preserving.
- **Bug fix** — regression golden first (the case must fail before the fix and pass after), then the fix. The golden lives in whichever `<NN_>` bucket matches the bug's observable category.
- **Coverage signal from `kio-ci report`** (a mutation survivor, a fuzz finding, a coverage delta) — fix at the layer that produced the signal, **and** twin user-visible shapes with a golden. The mutation harness runs only `cargo test`, so the killer for a mutation survivor is always an in-crate kio-rs test; when the pinned behavior is also observable through the public surface (an exit category, a diagnostic, an `equiv` verdict, runtime output), add a golden under the matching bucket in the same change so the behavior stays pinned across implementations, which no in-crate test does. Check the corpus for an existing case already pinning the shape first — the twin adds missing cross-implementation coverage, not duplicates. Internal-invariant gaps (slot arithmetic, memo internals, interner state) stay unit-test-only. A finding that exposes a real bug (a fuzz crash, a wrong result) follows the **Bug fix** row instead: regression golden first.
- **Unpinned user-visible behavior discovered** — by triage, review, code reading, or a question, with no change or report attached — treat the discovery itself like a coverage signal: add the golden in the matching bucket after checking for an existing case, with the same internal-invariant carve-out as above. A behavior worth wondering about is worth pinning; the corpus grows gap-driven, not only change-driven.
- **Tokenization or vocabulary change** — fixture under `test-data/highlight-corpus/` exercising the new shape, regenerated with `kio-ci test snapshots highlight-tokens -u`. The canonical vocabulary is the `TokenKind` enum in `kio-rs/src/tokens.rs`; growing the vocabulary means adding a variant there and regenerating the fixtures in the same change.

## Selecting native checks

`kio-ci test preview` lists the standard checks that apply on this platform.
Without a profile, `kio-ci test run` discovers local tools and samples one
applicable host per case. It selects all ordinary and direct Kio′ goldens,
emissions and proof-of-concept cases, up to 50 dynamic Kio′ cases per bucket,
up to ten castles and ten contributions, and 200 generated programs.

- `--profile=linux-ci` samples the pinned hosts and tool versions. It samples
  up to 100 goldens per bucket, ten dynamic cases per bucket, one emission
  per backend and ten cases each for castles, contributions and POCs.
- `--profile=exhaustive` requests every eligible case, all pinned hosts and
  both distinct version endpoints. The generator still has its own count.
- `--profile=macos-ci` and `--profile=windows-ci` select the portability
  checks for each hosted job.

Use `kio-ci test profile show NAME` for the equivalent command. Pass a path
to narrow a profile. For example, `kio-ci test preview --profile=linux-ci goldens`
shows just the golden selection. An explicit global case policy replaces all
inherited caps. A scoped policy replaces only that group's caps. Changing
the host pool also changes the default version policy to match the new pool.

## Proof checks

On Linux and macOS, `kio-ci test run verify-proofs` runs the
[verification suite](verification/README.md) with `kio` and `kio-prime`
from the same build. The suite checks Lean and
Verus proofs, tests that deliberately incorrect variants fail, and compares
the Lean model with both compilers. To run it independently and build the
two compilers from source, use `sh verification/check.sh`.

## Harness impl-list parity

Use the [backend catalog](ci/src/toolchain/catalog.rs) for the executable
host set. Register each generation and its supported tools once. Check
catalog coverage against the compiler and make the default selection
and any exclusions visible in `kio-ci test preview`. A suite with narrower
scope needs a reason. For example, the Kio′ frontend is exercised
through JavaScript and the loader uses its own interpreter.

`repo-lint/emissions-corpus` checks the backend buckets against the
specifications and requires a `HOST_INTERFACE` case for each backend.
When adding a backend, run an independent host client through the documented
integration even if the sample picked another case. For each backend with
checked host calls, include the [ordinary and checked comparison](test-data/emissions/README.md#host_interface).
Check source invariants
and the direct and dynamic Kio′ passes separately from backend coverage.

## Local iteration

[Build the launcher](ci/README.md#run-a-standalone-tool). The examples below
assume `kio-ci` is on PATH. Replace `preview` with `run` to execute a selection.

| Goal | Command |
| --- | --- |
| Inspect the available host pool and sample | `kio-ci test preview goldens --sample-cases=2 --case-seed=review` |
| Run a program, lint it and compare both compilation routes on the applicable pinned hosts | `kio-ci test run goldens/00_success/exec_hello_world --also-lint --compare-kio-prime --pinned-impls --all-impls` |
| Run a golden on both JavaScript and Rust | `kio-ci test run goldens/00_success/exec_hello_world --impls=js,rust --all-impls` |
| Run one emission case | `kio-ci test run emissions/python/return_path_binder_hygiene --impls=python` |
| Reproduce a generated batch | `kio-ci test run generative-tests --gen-count=10 --gen-seed=42 --impls=js` |

A named golden runs the checks its author specified. Use `--also-lint`
with `goldens`, `kio-prime` or `dyn-load-prime` cases to check formatting,
dependency copies, the Kio′ marker and compiler warnings where applicable.
Use `--lint-only` to repeat just that work. Lint can run `kio check` to
collect warnings. Only the case itself tests the expected exit status
and diagnostics.

For named `goldens` and `kio-prime` cases, use `--compare-kio-prime` to
compare generated files for a buildable package even when its case does
not require it. Use the separate verifier paths below to test the same
golden with the Kio′ frontend or loader. Use case sampling options only on
groups. Keep the printed pool, tools and seeds together for replay.

### Combining golden checks

`kio-ci test run goldens` includes ordinary cases, the Kio′ frontend
and the dynamic loader. Each verifier draws from its own eligible inputs.
An explicit host list such as `--impls=rust` selects ordinary cases alone.
Add `--impl-verification=kio-prime` or `--impl-verification=dyn-load-prime`
to include either verifier. Both flags can be used together.

```sh
ci/target/debug/kio-ci test preview goldens --impls=js --impl-verification=dyn-load-prime --case-coverage=goldens:2 --case-coverage=dyn-load-prime:smoke --case-seed=review
```

This selects up to two ordinary cases per bucket plus the loader smoke
set. The more specific policy wins in either argument order. Without it,
the loader inherits the golden cap. A coverage option for a verifier that
is outside the selection is an error. Use `dyn-load-prime` on its own to
exercise the loader without the ordinary suite.

### Checking the Kio′ frontend

Run `ci/target/debug/kio-ci test preview kio-prime` to see the cases
marked `IS_KIO_PRIME` without `SKIP_KIO_PRIME_RUN`. The `kio-prime`
frontend checks the original sources against the strict Kio′ grammar.
The two executables share one compiler library. The `hygiene/kio-rs`
check also compiles the Kio′ frontend without the surface feature.

```sh
ci/target/debug/kio-ci test run kio-prime/00_success/exec_hello_world --also-lint --compare-kio-prime
ci/target/debug/kio-ci test preview kio-prime --sample-cases=2 --case-seed=review
```

Use `--lint-only` to lint the case without executing it. The host is always JavaScript with QuickJS. Cases that require a
different host retain their source checks in a group run. To use an
existing `kio-prime`, set `KIO_PRIME_BIN` to its path. See the
[compiler selection rules](ci/README.md#run-a-host-example) for scripts,
round trips and a custom `KIO_BIN`.

### Checking the dynamic loader

Use `ci/target/debug/kio-ci test run dyn-load-prime/00_success/exec_hello_world --also-lint`
to build a Kio′ image and load it with `dyn_load_prime`. The loader runs in
QuickJS. The guest runs inside the loader. The test compares output and exit
status with the same golden used by the compiled hosts.

The `dyn-load-prime` group samples up to 50 marked cases per bucket by
default. It checks every marked source even when the guest is outside the
sample. To see the draw, run
`ci/target/debug/kio-ci test preview dyn-load-prime --case-seed=review`.

### Tool versions

Each chosen backend exercises every applicable generation baseline on ordinary cases. Set `--impl-version` independently of backend and case sampling.

| Policy | Versions run for each baseline |
| --- | --- |
| `any` (discovery and named pools) | Draw one compatible installed version from `PATH` and the user and project mise stores. This can include unpinned versions. |
| `sample` (pinned pool) | Draw one of the pinned lower and upper versions. |
| `lower` | Use the exact pin for the baseline's floor. |
| `upper` | Use the pin for its ceiling, or the implementation's latest pin when there is no ceiling. |
| `both` | Use both pins, deduplicating identical selections within the baseline. |

The [baseline catalog](ci/src/toolchain/catalog.rs) records inclusive
compatibility bounds by release line. Compiler hygiene checks every
concrete generation and its JavaScript edition where applicable, even
with a single backend selected. The floor and optional ceiling belong
to the generation. The latest reviewed pin belongs to the implementation.
For a generation supporting lines 1 through 3, `both` exercises the
pins for 1 and 3 even when the implementation's latest pin is 4.

Discovery uses `any` by default. It reports and skips a backend missing
a required version. A named pool requires each requested backend.
With `--impl-version=sample`, either can use the upper pin alone with a
notice if the lower pin is missing. The complete `--pinned-impls` pool
defaults to `sample` and requires both pins. An empty pool fails.
A compiler error after selection fails the check.

Use `--impls=python@3.10.22,rust --all-impls --impl-version=both` to fix the Python
version and apply the policy only to Rust. Omit `--impl-version` if all
names have versions. For JavaScript use an edition such as `js@es2020`.
Discovery never downloads a tool.

When building an ordinary successful program or comparison case with
one regular manifest, the runner can select a generation in a private
copy. Use `FIXED_BASELINE` to test the written selector itself, including
an omitted or invalid selector. Custom scripts, error cases and known
failures preserve the original selectors. Contributed cases use the
verified upper versions.

JavaScript executes in embedded QuickJS. For TypeScript the selected
`tsc` checks types before QuickJS runs the JavaScript. To exercise a
fixed host program against newly emitted code, use `kio-ci test list baseline`
and choose a generation. For example, `kio-ci test preview baseline/ts/v5_0`
shows both endpoints. `kio-ci test run baseline/js/es2020/upper` runs
the JavaScript host with the upper Node pin.

| Pool | Default per case | With `--all-impls` |
| --- | --- | --- |
| `--discover-impls` (default) | One compatible local host | Every compatible local host |
| `--pinned-impls` | One host from the complete pinned pool | Every applicable pinned host |
| `--impls=js,rust` | One applicable host from the pair | Both where applicable |

Work-unit and compiler concurrency are separate native scheduler resources.
`--jobs=<N>` limits concurrent checks in this run. The default is the
available work capacity, normally `std::thread::available_parallelism`.
With eight slots, `--jobs=1` lets this run use one and leaves up to
seven for other runs. `--scheduler-compiler-jobs=<N>` caps top-level
Cargo, compiler-producing Kio commands, and native-runner, host-doc, and
custom-`run.sh` compiler invocations across participating sibling worktrees.
It does not count Cargo's individual `rustc` children. With no compiler
override, the scheduler uses paced, best-effort CPU/memory feedback within
live CPU and explicit fixed-capacity limits. This is adaptive admission, not
a per-command memory reservation or an OOM guarantee; see the
[omitted-capacity policy](ci/infra/kio-ci-scheduler-rs/README.md#omitted-compiler-capacity).
Check `kio-ci scheduler status` before changing a shared limit. Set it once
at startup or use `kio-ci scheduler set --compiler-jobs=N` during a run.
Omitting the startup option preserves the current setting. A producer's
lower cap still applies. Use `--compiler-jobs=auto` on `scheduler set` to
restore adaptive scheduling. The setting expires after the last run and
compiler request exit.
`KIO_CI_SERIALIZE_CARGO=1` requests an additional capacity-one Cargo
permit for standalone `kio-ci exec cargo` invocations. Acquire resources
in order from work to Cargo to compiler. These options constrain concurrency
without changing which tests run.

Standard cases can reuse typed modules during a run. Custom `run.sh`
cases run in private copies with their own typed caches. For a failed
script, use `--keep-failed` to retain its directory for inspection.

### Case coverage

Use `--sample-cases` for each suite's sampling defaults, `--sample-cases=N`
for a cap or `--all-cases` to remove caps. These choices are independent
of the backend pool and `--all-impls`. The [default selections](#selecting-native-checks)
differ by suite and profile. Sampling counts goldens per exit-code
bucket and emissions per backend. Lint checks continue outside the
runtime sample. A `KNOWN_FAILING` reproducer always runs so an unexpected
success exposes a stale marker.

To change one suite, pass `--case-coverage=SUITE:POLICY`. For example,
`--case-coverage=castles:all` expands just the castles.
For new or behaviorally edited goldens use the exact case name with
`--also-lint`. For cases that generate host code, add `--pinned-impls`
and `--all-impls`, plus `--compare-kio-prime` for a buildable package
as [above](#local-iteration). Also run the
corresponding direct and dynamic Kio′ paths where applicable.

The broad gate normally retains the dynamic-Prime sample of 50 cases per bucket, supplemented by exact tests for affected behavior. Use `--case-coverage=dyn-load-prime:all` when changes to dynamic loading, interpretation, or shared execution have sufficiently broad effects that focused tests plus sampling cannot adequately cover the risk; explain that risk explicitly. An isolated host-backend change, a new runner operation, or a closeout gate does not by itself require full dynamic coverage. A new operation still needs its exact regression and relevant existing-operation controls, and every new or behaviorally edited golden retains the mandatory coverage above.

## Coverage tracking

The optional kio-gen coverage audit runs the hand-written goldens once. It uses `cargo-llvm-cov` to measure their profile alone and the same profile combined with the separate profile of a fresh kio-gen batch. The difference is kio-gen's *additional* line coverage for those selected workloads.

- **Measures:** kio-gen's contribution to overall line coverage on a 500-case batch.
- **Doesn't measure:** total coverage, per-test coverage, per-module thresholds.
- **No coverage gate in CI.** Coverage is a leading indicator of test gaps, not a contract; gating on it would incentivize test padding more than test quality. The trend is informational. If a future incident traces back to a measurable coverage gap, that's the signal to revisit the policy.
