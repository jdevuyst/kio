# Tests

These fixtures exercise Kio through the [CI launcher](../ci/README.md).
The cases and their indexes live here. The checks and independent host
runners live under `ci/`.
See [the testing guide](../TESTING.md) for the scope of each suite.

Seven corpora:

- **`test-data/goldens/`** — hand-written, version-controlled cases pinning specific observable behavior across implementations.
- **`test-data/emissions/`** — one-backend, success-only cases compiling independently authored public hosts or pinning durable specified/measured generated-artifact facts. Contract in [`test-data/emissions/README.md`](emissions/README.md).
- **`test-data/highlight-corpus/`** — lexer-level tokenization fixtures used by the three-way highlight-agreement check.
- **`test-data/kiodoc-cases/`** — markdown fixtures driven by `kio doc check` / `kio doc build`.
- **`test-data/poc/`** — adopter-grade Kio modules carrying a comprehensive API surface and a battery of `equiv` law blocks; CI runs `kio check` + `kio test` + per-backend `main` execution against each.
- **`test-data/castles/`** — larger composed Kio programs (algorithms, toy games, parsers, simulations, puzzle solvers) run end to end through the standard runner path; success-only, sampled per run.
- **`test-data/contrib/`** — community-contributed cases from the contribution lane ([`CONTRIBUTING.md`](../CONTRIBUTING.md) § Contribute an example program or library); small self-contained cases — a program (`run.args`), a library (`run.test-only`), or a bug reproducer (`KNOWN_FAILING`) — each directory named after its contributor. Case contract in [`test-data/contrib/README.md`](contrib/README.md).

The [generator](../ci/infra/kio-gen-rs/) writes a batch of cases to a temporary directory and prints the seed for reproducing them. When a generated case exposes a bug, reduce it to a golden that checks the same behavior.

## How kio-ci finds and runs cases

Consider `goldens/00_success/exec_hello_world`. Its directory gives the
case its name. The files inside tell `kio-ci` what to run and how to
judge the result.

1. **Find the case.** The launcher scans the suite directory for a regular
   `expected.exit` file. Its parent is the case directory. The path relative
   to the suite becomes the case name. The scan skips directory symlinks.
   If it finds a `run.*` or `expected.*` file, `COMPARE_KIO_PRIME`, `case.txt` or a `workdir/`
   outside any case, it reports the missing `expected.exit` before sampling.
   In a golden, the bucket (`00_success` here) also tells you which exit
   status to expect.
2. **Choose the operation.** This
   example has `run.args`, so the launcher builds the package in `workdir/`
   and passes `--protocol testapi-print` to a host runner. Other modes include checking
   a package once and running a custom script. See the
   [case layout](#golden-test-case-layout-test-datagoldens) for the file
   formats. An optional [`case.txt`](#where-case-commentary-goes) explains why the case exists.
3. **Select checks.** The package targets and available tools determine
   which hosts can run the example. Its `IS_KIO_PRIME` and `DYN_LOAD_PRIME`
   markers also make it eligible for two other suites. `kio-prime` uses
   the strict Kio′ frontend. `dyn-load-prime` loads and runs the compiled
   Kio′ program.
   Sampling cases and choosing hosts are separate decisions. A case left
   out of a runtime sample can still have its sources checked.
4. **Compare results.** The launcher checks the exit status, standard
   output and diagnostics against the case's expected files. A failed
   comparison identifies the case and gives a command to rerun it.

To follow this example from discovery to execution, try the following
from the repository root.

```sh
kio-ci test list goldens
kio-ci test preview goldens/00_success/exec_hello_world --impls=js --also-lint --compare-kio-prime
kio-ci test run goldens/00_success/exec_hello_world --impls=js --also-lint --compare-kio-prime
```

The program runs under QuickJS. `--compare-kio-prime` also compares the
generated JavaScript from both compilation routes. `--also-lint` adds a
separate `[lint]` result for the example’s formatting, dependencies and
Kio′ marker. Use `--lint-only` without a host selection to repeat just
the lint checks, including compiler warnings.

The [emission](#emission-case-layout-test-dataemissions),
[POC](#poc-case-layout-test-datapoc), [castle](#castle-case-layout-test-datacastles),
[contribution](contrib/README.md) and [documentation](#the-kiodoc-corpus-test-datakiodoc-cases)
suites each restrict the layout and execution modes. The
[highlight corpus](#highlight-corpus-test-datahighlight-corpus) pairs
source files with token snapshots instead. Generated cases are created
from a seed for the duration of a run.

### How focused checks choose examples

Start with what the files already tell you. For example, `run.args` selects
a standard build, so it needs no separate marker for that.

Use a **marker** when a property belongs to the case. Any number of cases
can qualify. For example, if you copy a `HOST_INTERFACE` case to test a
second host function, the copy is another host interface test.

Use an **index** in `meta/` when a check needs a particular case or set of
cases. Copying a host interface test should leave the choice of program
for `baseline/js/es2020` unchanged.

- [goldens.toml](meta/goldens.toml) names directories under `goldens/00_success/`.
  `loader-smoke` must select at least one case. Every entry must still
  qualify for `DYN_LOAD_PRIME`, even if other entries can run. `cache-isolation`
  supplies one program for checking where the host runners write their caches.
  `rust-output` lists the programs built twice to compare the generated Rust.
  `compare-kio-prime` selects law examples for the suite’s additional
  [compiler comparisons](#compare-compilation-routes) and the JavaScript
  compile sweep.
- [baseline-witnesses.tsv](meta/baseline-witnesses.tsv) selects an
  [emission case](#emission-case-layout-test-dataemissions) for each backend
  and language generation.
- [poc.tsv](meta/poc.tsv) pairs each shared package role with a directory
  under `poc/`. Separate the two fields with a tab. The generator reads
  modules from the `macro-library` package. The interpreter checks build
  a driver from the `dynamic-loader` package. Each role occurs once.
  A package move also needs the usual updates to its consumers, such as
  relative paths in dependency files and scripts.

Adding an ordinary case takes no index entry. If you move a listed case,
update its entry too. The next invocation reads the index from the
checkout. A check that needs an index fails if the index is missing, a
required selection is empty or a selected case cannot be found.

## Running

[Build the launcher](../ci/README.md#run-a-standalone-tool) and choose
a suite. Use `kio-ci test list SUITE` to find a case and `kio-ci test preview`
to inspect the exact selection before a run.

| Command | Default coverage |
| --- | --- |
| `kio-ci test run goldens` | Regular goldens, direct Kio′ cases and a dynamic loader sample |
| `kio-ci test run emissions` | All cases for the selected backends |
| `kio-ci test run generative-tests` | A seeded batch from `ci/infra/kio-gen-rs/` |
| `kio-ci test run kiodoc` | The documentation fixtures in `kiodoc-cases/` |
| `kio-ci test run poc` | Each library and its example |
| `kio-ci test run castles` | Up to ten larger programs |
| `kio-ci test run contrib` | Up to ten contributions plus any known failures |
| `kio-ci test run highlight-agreement` | Editor and compiler highlighting on `highlight-corpus/` |

The default draws one applicable host per case. Use `--all-impls` to
exercise every applicable host in the pool. Select available tools,
named hosts or the pinned pool as described in
[local iteration](../TESTING.md#local-iteration). Case sampling is
independent. Set `--jobs=1` for serial execution.

To [refresh expectations](../ci/README.md#refresh-expected-output),
pass named cases to `kio-ci test update-expected`. Add `--impls=HOST`
for a host case. Review the resulting changes against the contract.

## Golden / emission boundary

Goldens own cross-implementation language, diagnostic, and runtime behavior. A golden case's `*.kio`, `run.sh`, fixtures, and expected files never directly read, copy, grep, patch, import, or native-compile files emitted by a host-language backend. The standard runner protocols receive generated output directories opaquely, and generic harness-owned phase checks remain allowed.

Kio' is the deliberate exception: it is a specified backend-neutral phase artifact, so a golden may read or assemble emitted Kio' when Kio' itself, its independent verifier, or the `dyn_load_prime` boundary is the subject.

The fixed runner is the default public-interface oracle. Only backend-specific generated-host evidence that the runner cannot naturally and independently demonstrate lives in [`test-data/emissions/`](emissions/README.md): `HOST_INTERFACE` compiles a checked-in fixed host authored independently from the public backend spec; `ARTIFACT_SHAPE` pins only a durable specified fact or a portable proxy justified by a recorded measurement. An emission that merely duplicates a runner-proven contract is misplaced. Exact private helper spellings and other no-filesystem invariants belong in unit or mutation tests. Do not migrate incidental private assertions; delete them.

## Golden test case layout (`test-data/goldens/`)

`FIXED_BASELINE` preserves a standard fixture's written baseline selectors when
those selectors are its subject. Ordinary successful standard fixtures use the
baseline-parametric execution copies described in
[`TESTING.md`](../TESTING.md#local-iteration); custom/error fixtures already
preserve their source. The marker does not change backend eligibility, case
sampling, source checks, or expected results.

Cases are grouped under `test-data/goldens/<NN_category>/` directories where `NN` is the expected exit code and `category` matches a row in [`specs/exit-codes.md`](../specs/exit-codes.md). Filters match against the relative path. The one carve-out is the `90_runtime_exit` tier: its prefix is a tier label, not an asserted compiler category, because it holds cases that build and run and then assert the **program's own** runtime exit code ([`specs/exit-codes.md`](../specs/exit-codes.md) § Runtime exit codes). Cases there carry per-case `expected.exit` values — a program that builds cleanly and then exits `1` or `90` both belong — so `NN` there does not constrain a case's `expected.exit`.

Each case is a directory containing:

- `workdir/` — the directory where the case's Kio commands run. It may
  contain one package or an intentionally invalid package layout. When a
  case needs the shared POC `macros` library (`derive`, `match`, the
  spine palette, …), it declares a **path dependency** on the canonical
  `macros` package — a `<local>.dep.kio` at the package root:

  ```kio
  // macros.dep.kio
  dep macros;
  source { path "<rel>/macros.pkg.kio"; }
  ```

  and selects macros from the re-rooted modules
  (`import macros/derive {macro derive}`,
  `import macros/match {macro match}`). Run `kio dep fetch macros` and
  commit both trees. The originals in `deps/orig/macros/` retain the
  provider's declarations such as `mod derive;`. The files in
  `deps/remapped/macros/` use the case's module paths, such as
  `mod macros/derive;`. The case's own modules belong under `src/`.

  `repo-lint/golden-reference-deps` checks that cases use the shared
  library instead of placing copies or symlinks in their own sources.
  `repo-lint/dep-materialization` checks the committed dependencies.
- Choose one execution file. A [comparison](#compare-compilation-routes) can stand alone.
  - `run.args` — standard harness-owned execution. The launcher
    runs in `workdir/`, discharges `equiv` blocks with `"$KIO_BIN" test`
    unless the case carries `IS_KIO_PRIME`, then builds with
    `"$KIO_BIN" build "$KIO_TARGET"` and invokes the target runner through
    the harness's identity proxy. This path requires exactly one discoverable
    package, whose manifest is a regular, non-symlink `workdir/*.pkg.kio`
    file; an extra nested package root requires a custom `run.sh` that owns
    package selection. The proxy supplies `--package-name` from that filename;
    the source package name is only the backend's default-namespace input. A
    portable
    `--artifact-namespace <target-id>=<namespace>` entry in `run.args`
    overrides that default for one target: the harness consumes the mapping
    and forwards plain `--artifact-namespace <namespace>` to that target's
    runner. All other prepared `run.args` tokens follow, then
    `out/$KIO_TARGET`.
    Successful `kio test` output is suppressed; on failure the captured
    stdout/stderr are replayed to stderr and build/run are skipped.
    Arguments are whitespace-separated simple tokens; quoting, escapes,
    comments, shell operators, globs, and variable expansion are not
    supported. Empty, blank, and whitespace-only `run.args` files mean
    the default runner invocation.
  - `run.test-only` — leave this file empty to check a library’s laws.
    CI runs `kio test` once in `workdir/` and compares the report with
    `expected.stdout`. No build target or host runner is needed.
  - `run.check-only` — an empty golden execution file. The harness runs
    `kio check` in `workdir/` once per selected case and compiler binary,
    with the authored sources and the ordinary exit, output and warning
    assertions. A package can declare zero targets. Choose a test or runner
    mode if the case has reachable `equiv` laws to discharge.
  - `run.doc-check` — an empty file for a documentation case that runs
    `kio doc check` at the case root.
  - `run.observe` — generated cases only. This file names the
    runner protocol. The harness checks the control trace and compares
    the final integer with the Kio result using `equiv`. Preserve both
    checks when turning the program into a golden.
  - `run.sh` — custom execution script for cases that are not expressible
    as the standard test+build+runner path. A trusted golden script whose
    entire execution is independent of the target can declare
    `# ROUTING: case-binary` in its opening comments. It receives `$KIO_BIN`
    once per case and compiler and runs without `$KIO_TARGET` or `$KIO_RUNNER`.
    Both routes provide `"$KIO_CASE_TOOL"` for scripted checks. Use `lsp`
    to drive the language server, `docs` to check native documentation,
    and `inspect` for [emission checks](emissions/README.md). Keep host
    artifact inspection in emission cases. Pass the operation and its
    inputs explicitly from the script.
    For the default per-target routing the harness exports `$KIO_BIN`,
    `$KIO_RUNNER`, and `$KIO_TARGET`; `$KIO_BIN` is the configured Kio
    implementation routed through the harness's shared compiler admission.
    `$KIO_RUNNER` is the identity proxy described above. It supplies a default
    only for one discoverable package in a regular, non-symlink top-level
    manifest and only when the invocation has no explicit split or `=`
    `--package-name`; other scripts supply their ordered `--package-name` /
    optional plain `--artifact-namespace` descriptors to that same handle. Its
    `PATH` starts with proxies for Kio and the selected
    [host compilers and build tools](../ci/src/proxy/host.rs).
    A build and its child compilers share one compiler permit. Cheap
    queries such as `swift --version` run directly.
    When a script calls a compiler through a library, use
    `"$KIO_CASE_TOOL" compiler node inspect.cjs` for that invocation.
    Ordinary Node programs need no prefix. Use `$KIO_CASE_TSC` to locate
    the TypeScript library relative to the selected compiler.
    Scripts use `$KIO_BIN` for the configured implementation. A script
    invoking `kio-prime` uses the [selected companion](../ci/README.md#run-a-host-example). The
    script must preserve the inherited `PATH` prefix and invoke those tools by
    bare command name; absolute or previously captured tool paths bypass the
    harness proxy and are not valid corpus authoring. Prefer
    `run.args` for plain compiled-output execution. A custom `run.sh` may still
    invoke `$KIO_RUNNER` when the script also asserts behavior outside the
    standard path, such as CLI, formatter, or a Kio'-artifact round trip.
    A golden `run.sh` must not inspect or native-compile generated
    host-language files; move that subject to the emissions corpus.
- `input.stdin` *(optional)* — checked-in fixture stream fed to the
  executable test runner's stdin. Standard `run.args` cases receive it
  automatically; custom `run.sh` cases redirect it themselves.
- `expected.stdout` — exact stdout oracle.
- `expected.exit` — success/failure oracle; for goldens this must match
  the case's `<NN_category>` bucket, except in the `90_runtime_exit` tier,
  whose cases assert the program's own runtime exit code per case (see
  § Golden test case layout above and [`specs/exit-codes.md`](../specs/exit-codes.md)
  § Runtime exit codes).
- `run.args` FFI protocols — FFI-protocol goldens select non-default
  runner protocols here, for example:

  ```text
  --protocol bridge-product-roundtrip
  ```

  Protocol names and behavior are documented in
  [`ci/infra/kio-test-runner-rs/README.md`](../ci/infra/kio-test-runner-rs/README.md).
- `ffi_*` cases exercise the host interface through a runner protocol.
  Use `run.args` to select it. The coexistence cases use `run.sh` to pass
  both output directories to `--protocol coexist`.
  Keep the host code in the runner.
- `IS_KIO_PRIME` *(optional)* — a zero-byte regular file (no trailing newline) asserting that every regular-module `*.kio` source under `workdir/` parses against the formal Kio' grammar in [`specs/prime.md`](../specs/prime.md). The contract is **biconditional**: the marker exists iff there is at least one regular module and every selected module parses as Kio'. Count tracked modules, including remapped dependencies. Skip the saved originals in each package's `deps/orig/`. For a draft with no tracked files, check all candidate modules. Verified by the [source check](../ci/src/checks/source/prime.rs), which uses the standalone parser at [`ci/infra/kio-prime-check-rs/`](../ci/infra/kio-prime-check-rs/) as an oracle. Use `kio-ci test update-sources SUITE/CASE` to bring markers into agreement after a parser change. This also formats sources and refreshes applicable dependency trees.
- `SKIP_KIO_PRIME_RUN` *(optional)* — the file's presence excludes a case
  from the `kio-prime` execution group. The `IS_KIO_PRIME` source check still
  applies. Explain in the marker or `case.txt` which step needs the full
  compiler, such as a call that infers a type argument or a script that
  invokes `kio test`.
- `DYN_LOAD_HOST` — an empty file on a `00_success` case whose `run.sh`
  builds the [shared loader](meta/poc.tsv) and invokes `testapi-dyn-load`.
  The host check verifies the script's loader source, runner protocol and
  public bridge. It reports a missing marker even if the case directory
  has been renamed. The script still runs as written. A guest program
  uses `DYN_LOAD_PRIME` instead.
- `DYN_LOAD_PRIME` *(optional)* — marker opting a `00_success` case into the `dyn_load_prime` interpreter differential (the `dyn-load-prime` group; [`TESTING.md`](../TESTING.md) § Test layers). The marker is **derived, not curated**: `repo-lint/dyn-load-prime-coverage` recomputes each case's eligibility from its standard `run.args` path, successful expected exit, root manifest build block, and the shared protocol registry's exact dyn-load-prime support classification. `compile-only` needs only a loadable image; `construct-only` instantiates the exact empty-host package without an export; main protocols instantiate the selected exact host contract and invoke `main` in its exact declaring module; supported export protocols instantiate the same way and drive their surface scripts. Exact entry and contract compatibility are checked at runtime. The lint fails when an eligible case lacks the marker, an ineligible case carries one, or a marked case's manifest lacks a `target kio-prime` block.
- `SKIP_DYN_LOAD_PRIME` *(optional)* — opts an **eligible** case out of the differential. Unlike the other skip markers it must not be empty: its content states the reason, and the coverage lint rejects an empty one. Excessively expensive interpreted stress workloads may use this exception while retaining compact dynamic semantic coverage and full stress coverage on applicable backends; name that coverage in the reason and follow [Stress and semantic coverage](../TESTING.md#stress-and-semantic-coverage). It is not a way to hide an interpreter defect. A case that is mechanically ineligible needs no skip file — ineligibility is derived.
- `UNKNOWN_BUILD_TARGET` *(optional)* — empty marker for a custom `run.sh`
  whose subject is the build error from an unrecognized target. Requires
  expected exit 40 and at least one declared target. The case is target-agnostic
  for implementation routing because its invalid target cannot name a runner;
  it asserts the compiler diagnostic, not host execution. It retains ordinary
  implementation/case sampling, case-binary checks, and the custom-script
  exclusion from compile-only implementations. Never use it to bypass a valid
  target's applicability or a missing build block.
- `scheduling.json` *(optional)* — describe an exceptional case for a
  [cold start](../ci/README.md#scheduling-history). For example,
  `{"duration":"long","memory":"high"}` requests early dispatch and
  cautious overlap. Either property can stand alone. Use an optional
  nonempty `reason` string to explain why. Use a regular file and omit
  unknown properties, machine sizes and timings. Reassess each property
  when the case changes. Delete the file when neither property applies.
  These hints leave selection, verdicts and report order unchanged.
- `SKIP_KIO_FMT_CHECK` *(optional)* — skips the canonical-format check.
  The file can explain why. Use only when the case's subject is
  deliberately non-canonical input, such as formatter round-trip or
  parser-acceptance fixtures. Cases expecting compiler exit 11 are checked one file
  at a time so a deliberate syntax error does not hide other files that
  need formatting. Other cases fail on a formatter parse error.
- `expected.stderr.ignore` — empty marker file that skips the stderr
  assertion. This is the default for successful tool, build, and run
  cases: `expected.exit=0` already proves success, and stderr remains
  available for future warnings, diagnostics, progress, or other
  implementation-specific notes.
- `expected.stderr.grep` — POSIX ERE matcher. Each non-empty,
  non-comment line is a regex passed to `grep -E`; every regex must
  match somewhere in the actual stderr for the case to pass. Blank
  lines and lines beginning with `#` (after optional leading whitespace)
  are ignored, so the file can carry header comments. **The file must
  contain at least one regex line** — an empty or comment-only `.grep`
  is a harness error, not a free pass. Use this whenever stable stderr
  subject facts matter. Prefer one or two regexes pinning facts the case
  actually exercises, not full diagnostic prose. The case's bucket plus
  `expected.exit` already assert the exit-code category.
- `expected.stderr` — exact byte-for-byte stderr oracle. This is rare
  and reserved for cases where the whole stderr stream is intentionally
  under test, such as CLI UX silence, panic text, or program-authored
  stderr. The case must document why extra stderr would be a regression,
  either in `case.txt` or with a tight program-local
  source comment.

Exactly one stderr policy file (`expected.stderr.ignore`,
`expected.stderr.grep`, or `expected.stderr`) is required per case. If
more than one is present, or none is present, the runner fails the case
as misconfigured.

**Writing a `.grep` file.** One or two regex lines is usually right.
Pin the load-bearing stderr subject facts the test exercises, not full
diagnostic prose. Do not normally pin exact line/column positions, full
error sentences, category phrases such as `type mismatch` or `parse
error`, rendered source snippets, or complete help text; the case's
bucket plus `expected.exit` already assert the exit-code category.
Filenames, syntax tokens, names, roles, target names, and required
`help:` / `note:` presence are appropriate only when they are the case's
actual subject.

### Where case commentary goes

Put the reason for a case in `case.txt` at the root of the case. Explain
what could go wrong and why the expected result catches it. Include an
issue or spec reference when useful. A short paragraph is usually enough.
Omit the file when the purpose is already obvious. Contributed cases use
their required `README.md` for this explanation.

Keep required headers such as `# ROUTING:` and `# SUBJECT:` in `run.sh`,
along with comments that explain individual commands. The runner executes
the whole script. It never infers a simpler execution mode from its contents.
Keep explanations when switching modes and remove the previous execution
file. The harness rejects misspelled or conflicting `run.*` files.

Per-case `*.kio` files carry **only program-local notes**, and only where the WHY is non-obvious. Don't restate a standard `run.args` case's harness mechanics in the source. Default to no comments in `*.kio` if the code speaks for itself.

**Surface forms in non-`IS_KIO_PRIME` cases.** When a case is not marked `IS_KIO_PRIME`, its `*.kio` sources should use the surface forms described in [`specs/language.md`](../specs/language.md) (operators, tuple literals, `if`/`else`, `match`, spine macros such as `widen_sum` / `fit`, label-generated sugar, and algebraic macros when the case is specifically about them) rather than directly calling the underlying Kio' intrinsics. The exception is cases whose *subject* is the intrinsic itself.

### Invoking cases

Use one `run.*` file unless the case only
[compares compilation routes](#compare-compilation-routes). The launcher runs
the complete contents of a custom `run.sh` with embedded Brush in a
private copy of the case. Keep temporary files there. Inspect failures
with `--keep-failed`. The runner compares stdout, stderr and exit status
against the expected files.
Custom `run.sh` cases keep the same aggregate contract: their expected
files describe the script's observable result as a whole. Do not add
phase-scoped `build.*` / `run.*` files; if a phase-specific assertion
matters, encode it in the script and keep the oracle at the aggregate
stdout/stderr/exit level.

### Compare compilation routes

Kio can generate a host package directly or first translate the input to
Kio′ and compile that package for the same target. If the files must match
for a regression to pass, put an empty `COMPARE_KIO_PRIME` file at the
root of the golden case. Both builds must succeed and the output trees
must agree byte for byte. Set `expected.exit` to `0`. Put one package file
at the top of `workdir/` and declare at least one host target.

Use the marker alone when the comparison is the test. Record the
`kio test` report in `expected.stdout` for surface Kio. For a standalone
`IS_KIO_PRIME` comparison, leave `expected.stdout` empty and use
`expected.stderr.ignore`. Add the marker alongside `run.args` when the
program must also run. In that case, record the program’s output.
For example, [the callback case](goldens/00_success/exec_renamed_callback_binders/)
can print the right answer even if the two routes disagree about the
callback’s arguments.

The golden suite also compares other eligible packages. It reuses selected
law tests listed in [the compiler input list](meta/goldens.toml). For
those tests, `goldens/00_success/NAME` checks just the laws unless you
request `--compare-kio-prime`. The JavaScript compile sweep
(`golden-compile/NAME`) also builds the applicable packages. A claim about one backend’s public interface or
the specific contents of a generated file belongs in the
[emission corpus](emissions/README.md).

## Emission case layout (`test-data/emissions/`)

Run [`kio-ci test run emissions`](../ci/README.md#check-generated-host-code). Cases live at `test-data/emissions/<backend>/<case>/`, where every target uses the bucket's backend. The root package builds the backend-named target. A `HOST_INTERFACE` case can also compare named variants of that target or use additional packages. Every case is success-only, uses a custom `run.sh`, and carries exactly one empty marker: `HOST_INTERFACE` or `ARTIFACT_SHAPE`. `HOST_INTERFACE` requires `host/`; `ARTIFACT_SHAPE` forbids it. The complete structural and evidence contract is [`test-data/emissions/README.md`](emissions/README.md).

For `kio-ci test preview baseline/js/es2020`, the launcher reads the
[baseline index](meta/baseline-witnesses.tsv) from this checkout. Each row
pairs a backend and a generation with one `HOST_INTERFACE` case and the
driver it needs. The case name is relative to `emissions/<backend>/`.
Every supported generation must appear exactly once. Renaming a case in
this index requires updating its row.

Use `--sample-cases=1` to select one case per available backend.
For a single case, give its full name and backend.

```sh
kio-ci test run emissions/rust/callback_name_history --impls=rust
```

Emission evidence never satisfies a runtime backend-completeness cell. Keep the corresponding cross-backend runtime behavior in goldens and use emissions only for the generated-host boundary itself.

## POC case layout (`test-data/poc/`)

Run [`kio-ci test run poc`](../ci/README.md#check-proof-of-concept-packages). The corpus carries adopter-grade Kio modules — one per topic — whose source files are shaped so a user can copy them verbatim into their own package. See [`test-data/poc/README.md`](poc/README.md) for the corpus contract.

Cases live at `test-data/poc/<topic>/` (flat layout — no exit-code buckets, since every POC is a `00_success` shape by construction). Each case directory carries:

- `workdir/` — the reusable root Kio package, with `<topic>.pkg.kio` (carrying its `build { ... }` block), root library modules, and any committed materialized `*.dep.kio` dependencies. Library package names use the topic name (`optics`, `hkt`, `list`, …), not abbreviations.
- `WORKED_EXAMPLE` *(optional)* — an empty file identifying a worked example for the corpus audit. Without it the audit expects a reusable library. The marker leaves the execution steps in `run.sh` unchanged.
- `workdir/demo/` *(library POCs)* — a separate runnable package that imports the root package through `library.dep.kio`, binds host requirements with small adapter modules, and keeps runner-facing `testapi` modules out of the reusable library. Worked examples whose subject is the runnable mechanism itself may keep the entry package directly under `workdir/`.
- `run.sh` — chains root-package `kio check`, root-package `kio test`, then demo-package or worked-example build + run, all of which must exit `0`. `kio check` / `kio test` output is redirected so `expected.stdout` snapshots `main`'s output only.
- `expected.stdout`, `expected.exit`, and exactly one stderr policy file
  — checked against the actual run output, same as `test-data/goldens/`;
  `expected.exit` must contain `0`, with or without a final newline.

Use `kio-ci test run poc/macros --impls=js` for a focused run of
one library and its demo. A buildable root package also participates
in the Kio′ comparison independently of the custom script. Use `poc/macros --lint-only` to lint the package without running the script.

## Castle case layout (`test-data/castles/`)

Run [`kio-ci test run castles`](../ci/README.md#select-castle-programs). The corpus carries larger composed Kio programs — algorithms, toy games, parsers, simulations, puzzle solvers — run end to end through the standard runner path. They sit between minimized goldens and adopter-grade POCs: realistic composition, success-only, never reshaped to dodge a compiler gap. See [`test-data/castles/README.md`](castles/README.md) for the corpus contract.

Cases live at `test-data/castles/<name>/` as direct children (flat layout — no exit-code buckets and no nested case directories; every castle is a `00_success` shape by construction). Each castle directory carries:

- `README.md` — what the program models, the shape of `input.stdin` and where any fixture seed appears, what stdout means, what this castle adds.
- `workdir/` — the Kio package, with `<pkg>.pkg.kio` (carrying its `build { ... }` block) and the regular-module tree that provides `main`.
- `run.args` — the only execution file; normally empty (standard build-then-run path). A castle never carries a `run.sh`.
- `input.stdin` *(optional)* — present iff the package reads stdin via `read_ascii_line()`. Randomness is fixture data: a castle that needs a seed reads it from `input.stdin` and implements any PRNG in Kio.
- `expected.stdout`, `expected.exit`, and exactly one stderr policy file
  — checked against the actual run output, same as `test-data/goldens/`;
  `expected.exit` must contain exactly `0`.

Sampling limits the programs built and run. All castles retain their
source checks. Use the reported seed to reproduce a sample, or name a
program to run it directly.

```sh
kio-ci test run castles --case-seed=review
kio-ci test run castles/array_log_compactor --impls=rust
```

## The kiodoc corpus (`test-data/kiodoc-cases/`)

Run `kio-ci test run kiodoc`. Each case is a package whose `pkg.pkg.kio`
declares its documentation. Use an empty `run.doc-check` for a plain
`kio doc check`. Use `run.sh` for more involved cases, such as building
a site and checking the generated files. Both start in the case root.
The same stdout, stderr and exit expectations apply. The repository's
own docs have separate checks.

## Highlight corpus (`test-data/highlight-corpus/`)

The highlighting gate checks each fixture, and the snapshot command supports focused updates.

- `kio-ci test snapshots highlight-tokens` diffs `kio debug tokens` over each fixture's `source.kio` against `expected.tokens.json`. Pass `-u` / `--update-expected` to refresh after a vocabulary change.
- `kio-ci test run highlight-agreement` checks the snapshot and uses the same compiler dump for three-way agreement: kio-rs reference ↔ tree-sitter grammar (`tools/tree-sitter-kio/`) ↔ TextMate grammar (`tools/textmate-kio/`). The Node.js driver lives at `tools/highlight-agreement-js/check.mjs`, runs fixtures concurrently, and loads tree-sitter in-process from a freshly generated WASM parser. Every positive classification must match the reference. Provider-dependent bracket runs and bracket-led call arguments may remain silent under an exact aggregate source span because the independent grammars do not carry the compiler's selected operator scope.
