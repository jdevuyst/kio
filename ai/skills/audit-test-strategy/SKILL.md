---
name: audit-test-strategy
description: Verify spec→test coverage, golden/emission hygiene, test placement per TESTING.md, generator surface coverage, kio-prime gate, and the redundancy promise that each test layer catches what others miss
allowed-tools: Read, Grep, Glob, Bash
---

# Test-strategy audit

The test corpus exercises the effective authorized contract: the baseline specifications plus specific prior user approvals, not authority supplied by tests themselves (see `TESTING.md` and [`ai/topics/repo-layout.md`](../../topics/repo-layout.md)). The interesting question is **spec→test coverage**, not line-coverage of `kio-rs/`. This skill checks the corpus is structurally aligned with what the project commits to support.

Read `TESTING.md`, `test-data/README.md`, and `test-data/emissions/README.md` before starting.

Start with source, test assertions, and existing execution receipts. Execution
suggestions below are subject to § 7; this audit does not itself authorize a
broad suite or full dynamic-Prime run.

## 1. Spec→test coverage

For each behavior named in `specs/`:

- `specs/language.md`, `specs/prime.md`, and `specs/formal/elaboration.md` — every surface form (operators, tuple literals, generic imported block calls including `if`/`else`, `scope`, `do`, and `match`, the reference coercion-macro palettes (algebraic `iso` / `into` / `onto` / `align` / `ease` / `atom`, spine `fit`, `reorder_sum`, `reorder_prod`, `narrow_sum`, `narrow_prod`, `widen_sum`, `widen_prod`, `flatten_sum`, `flatten_prod`, `one_sum`, `one_prod`), `derive`, UFCS, `.stem. { ... }` placeholder lambdas, `lit` declarations, compact nominal expansion, `op`, `equiv`) should have a golden under `test-data/goldens/` exercising parse, typecheck, and (where applicable) build. Each macro should have at least one *subject-focused* golden whose source's primary purpose is that macro's defining rule, plus a boundary-rejection golden in the matching error tier. The coercion palettes and library-defined control forms are user-defined libraries; their per-form rule semantics are exercised and documented by the `test-data/poc/macros/` package and its case study `docs/poc/macros.md`, not by `specs/`.
- `specs/grammar.md` — each production layer (Kio' / surface / package files) should have golden coverage in `test-data/goldens/`.
- `specs/package.md` — each file kind and required field should have a golden that fails when the field is missing/wrong.
- `specs/exit-codes.md` — match each documented status to its producer and a test that actually observes it. Trace golden verdicts through `ci/src/checks/cases.rs`. The [runtime-exit tier](../audit-corpus/SKILL.md#goldens-1-exit-code-buckets) reports the host program’s exit. A program returning 90 cannot demonstrate `--deny-warnings`. Check the Kiodoc corpus and CLI integration tests too, including successful controls for the same commands. Identify any missing golden, the evidence available elsewhere, and statuses with no reachable producer. Listing a number in help or `kio explain` only tests the reference.
- `specs/cli.md` — each subcommand and flag should have an exercising golden.
- `specs/backends/*.md` — each emitter should have cross-implementation build / loading / FFI runtime goldens for its documented semantics, including polymorphic host function signatures, higher-rank type parameters (`forall`-quantified arguments), existential types, and brand-based HKT. Those goldens use a fixed ordinary runner protocol and pass generated directories opaquely; the runner's ordinary host compile/load/run is the default public-interface oracle. Add backend-specific `HOST_INTERFACE` emission evidence only for a documented public-host fact that the runner cannot naturally and independently demonstrate. A mechanically-wide host may be generated only from fixed checked-in parameters and never by reading emitted output. A durable output path, manifest, language-mode, named public-file, or measured optimization fact may instead have an `ARTIFACT_SHAPE` emission. An emission that merely duplicates a runner-proven contract is a finding. Emissions supplement the runtime goldens and never satisfy their coverage cells. A genuine per-backend impossibility still needs matching concrete-caveat banners in the backend spec and host guide plus an emitter comment at the exact degradation site citing the detailed spec section.
- `specs/style.md` — formatter goldens should exercise each canonicalization rule.

Compile a list of un-covered behaviors.

### Expression-grammar compositionality

Inspect `kio-rs/src/pass/parser/compositionality_tests.rs` and its execution
evidence; run a focused check only under § 7. Its
declarative grammar-keyed matrices must stay aligned with the bounded
`specs/grammar.md` inventory and cover eager/forced-lazy parsing, exact AST
topology through pretty/reparse and formatter idempotence, raw versus typed
`CallArg` ambiguity, precedence and scope boundaries, and open-world changes
that add only unselected declarations. Treat an inventory or matrix failure as
coverage evidence or a contract question; it does not authorize changing
accepted syntax or parser behavior to make the audit green.

For grouping parentheses, apply the
[cross-context syntax guidance](../../topics/language-surface-tooling.md#consistent-syntax-across-contexts).
Check focused bare/grouped/nested-grouped witnesses at actual value/type entry
points, including configuration defaults and applicable Kio-family file kinds.
Assertions must establish preserved meaning and formatter/reparse behavior,
with focused rejection/diagnostic evidence for deliberate restrictions.
Argument lists, patterns and operator grammar need controls for their distinct
roles. Shared grammar helpers are preferable to duplicated parsing, but helper
tests alone do not establish contextual coverage. Classify missing evidence
without inventing acceptance authority or expanding execution scope.

Operator tests must pin grouping or lowered meaning, not only acceptance and
formatter idempotence. Include competing parenthesized trees, final-word atoms,
opposing chain permissions, and definition-validator branches. Whitespace and
comment mutations use independently specified legal gaps, not reparsing success
to decide which mutations count. Keep controls for whole symbol words and native
adjacency, compact/spaced bracket convergence, signed literals and raw comments
at marker edges. Check applicable grammar consumers and generator coverage;
compiler-only assertions do not establish editor or independent-Prime agreement.

For analogous block fields, test the shared semantic roles and their contextual
entry points, including default/absence and comment behavior. Distinguish
existing references from new-name declarations and collections; parentheses
acceptance alone does not establish field consistency.

## 2. Goldens hygiene

Apply [`TESTING.md` § Corpus and expected-output maintenance](../../../TESTING.md#corpus-and-expected-output-maintenance)
when inspecting corpus changes. Flag migrations, added annotations or refreshed
expectations that hide an unapproved break; trace break approval through
`review-commits` § Behavioral-contract authority rather than inferring it from
green tests. Verify focused evidence remains for still-supported older forms,
including the original inference/syntax subject and bug reproducers, without
requiring the whole corpus to stay unchanged. Incidental human-readable `stderr`
wording/layout changes are not approval findings when category, meaning and
useful information are preserved; explicitly contracted output and
machine-readable formats are not incidental presentation.

Deprecated-history behavior needs paired host-source evidence: an unchanged
old host still compiles where the backend claims source stability, and a new
host implementing/selecting live items only also compiles. Assertions cover
the complete emitted history-only transitive closure's deprecation markers, a
live-plus-history declaration that remains nondeprecated, and absence from
loader matching and runtime/package dispatch. A separate witness constructs
incompatible declaration epochs at one exact identity and proves the planner
omits every affected retained root and dependency; a paired live-dominance
witness proves current declaration meaning is undisturbed. A runner that
silently supplies retained items cannot substitute for the live-only host
control.

ai/topics/repo-layout.md is explicit: "Goldens are language-level fixtures, not implementation tests — case files (`*.kio` source, `run.sh`, `expected.*`) must not name implementation internals." For each case under `test-data/goldens/`:

- Grep `*.kio`, `run.sh`, `expected.*` for kio-rs function names, module paths, struct/type identifiers.
- Comments explaining what's being tested should use spec / language vocabulary, not "the `<crate>::<module>::<fn>` walker."
- Case-owned code must not directly read, copy, grep, patch, import, or native-compile a generated host-backend file. Review every case reference to `workdir/out`, target output paths, host-language extensions, or native compiler commands. Passing an output directory opaquely to a fixed runner protocol is allowed; the runner owns ordinary artifact loading and compilation.
- Kio' / Kio-prime is the explicit exception because it is a specified backend-neutral phase artifact. A golden may read or assemble Kio' when that artifact, its grammar/round trip/verifier/evaluator, or the dynamic-load boundary is the subject. Generic harness-owned phase checks are also allowed. Neither allowance extends to host-backend output.
- Hits are findings.

Run the structural emissions guard before the manual judgment pass:

```sh
kio-ci test run repo-lint/emissions-corpus
```

A failure is a finding. The lint checks the conventional backend-first marker,
scratch-isolation, and target structure for the emissions corpus. Golden-owned
host-artifact consumption is a manual placement review: inspect the references
listed above in context, including the opaque-runner and Kio' exceptions. Manual
review also owns whether an asserted host surface or artifact fact is
independently authored and durable.

## 3. Test placement

`TESTING.md` has the decision tree for where a new test goes (kio-rs unit test vs golden vs generative vs check). Walk recent test additions (`git log --since="3 months ago" --diff-filter=A --name-only -- 'test-data/' 'ci/infra/' 'kio-rs/'`) and check each landed in the right place:

- Implementation-detail tests → kio-rs unit tests (under `kio-rs/src/**/tests` or `kio-rs/tests/`).
- Language-behavior fixtures → `test-data/goldens/`.
- Generated public host ABI → first use a fixed independent runner protocol and cross-implementation golden. Only a backend-specific public-host fact that protocol cannot naturally prove belongs in one `HOST_INTERFACE` case under `test-data/emissions/<backend>/<case>/`, with a public-spec host determined independently from emitted output (normally fixed source; only mechanically-wide repetition may come from fixed checked-in parameters). Filesystem facts use `ARTIFACT_SHAPE` only when durable and spec- or recorded-measurement-backed.
- Private generated invariants that do not require a filesystem → kio-rs unit or mutation tests. An incidental private artifact assertion with no durable contract or measurement role is deleted, not migrated.
- Differential / property-based → `ci/infra/kio-gen-rs/`.
- Per-case assertion logic → `ci/src/checks/cases/` and `ci/src/checks/expected.rs`.

A misplaced test is a finding.

### Supporting evidence

Apply the [audience check](../../topics/audience.md#check-for-a-change-of-reader)
to the evidence pages. Distinguish steps a reader needs to reproduce a
claim from instructions for maintaining the page or reviewing later changes.
Flag misplaced instructions and identify the topic or skill that owns them.

Check that `TESTING.md`'s evidence pointer resolves and its placement guidance
agrees with [`repo-layout.md` § Evidence records](../../topics/repo-layout.md#evidence-records)
and [`evidence/README.md`](../../../evidence/README.md); its subject-page index
must match the directory and link to existing records. Evidence records support
decisions; they neither define contracts nor discharge executable regression
coverage. Flag records counted as tests, historical measurements treated as
current validation or ordinary speed thresholds, and duplicated inventories
that have drifted. Changes to this boundary must keep the strategy and owning
guidance paired.

### Determinism and timing

Apply [`TESTING.md` § Deterministic tests](../../../TESTING.md#deterministic-tests)
across unit, integration, corpus, editor, and harness tests. Inspect clock reads,
elapsed-time assertions, sleeps, polling deadlines, and unseeded randomness.
Flag ordinary speed thresholds, sleep-based coordination, and retries that hide
failures. Distinguish generous hang safeguards and controlled-clock tests from
speed assertions. For dedicated blowup regressions, verify the explicit resource
subject and portable bound; prefer operation counts or structural growth checks.
Optimization guards must fail when the optimization is disabled without relying
on a noisy timing comparison. Report violations under test-suite reliability.

## 4. Generator surface coverage

`ci/infra/kio-gen-rs/` is a differential generator — it should track the actual surface. Compare against `specs/grammar.md`:

- Productions in the grammar that the generator doesn't emit are coverage gaps.
- Productions the generator emits that the grammar doesn't include are bugs (the generator has fossilized against an older grammar).

Run `ci/infra/kio-gen-rs/` briefly if the working tree builds it, and spot-check the generated programs against the current grammar.

## 5. kio-prime gate

Inspect `kio-ci test list kio-prime` against `IS_KIO_PRIME` and `SKIP_KIO_PRIME_RUN`. Check every exclusion and compare marker coverage with the independent [source check](../../../ci/src/checks/source/prime.rs).

- Each `IS_KIO_PRIME`-marked golden parses successfully under `kio-prime`.
- No `IS_KIO_PRIME` case contains a surface-only form (that would be a contradiction).
- Cases that exercise surface-only forms are NOT marked `IS_KIO_PRIME`.

## 6. Strategy redundancy

`TESTING.md`'s premise is that each test layer catches what the others miss — hand-written goldens pin cross-implementation language/diagnostic/runtime behavior, backend-first emissions independently pin public generated-host interfaces or durable artifact facts, generative tests fuzz the surface, the `fmt_*` golden corpus locks formatter idempotence and canonical form, the highlight-corpus pins lexer-level tokenization, per-case checks add ad-hoc assertions, and the POC corpus (`test-data/poc/`) exercises whole-library ergonomics + `equiv` law batteries that no other layer covers. The audit verifies that promise: every load-bearing behavior is exercised by at least one layer, and behaviors warranting more than one cover are not silently single-covered. Emissions are supplemental evidence and are never counted as a runtime backend-completeness cell.

Check the `fmt_*` goldens for each canonicalization rule identified in `specs/style.md`. The [source check](../../../ci/src/checks/source.rs) checks formatting on eligible case inputs. Separately, [`fmt-canonical-tree`](../../../ci/src/checks/integration.rs) requires every tracked `.kio` file outside `test-data/` to parse and be at the formatter’s fixed point. An unexpected parse error must fail the check. In a parse-error case, check that a broken file cannot hide an unformatted sibling. Flag any rule without a dedicated exerciser.

Apply the [canonical-formatting guidance](../../topics/language-surface-tooling.md#canonical-formatting-not-spelling-preservation)
when assessing that evidence. Idempotence proves a fixed point, not the right
canonical choice or preserved meaning. Require paired spellings for specified
normalizations and comment-bearing controls on removed syntax. Inspect the
generative comment test's injection domain: comments only on canonical line
ends do not cover first-pass loss or token-interior ownership. Verify actual
README and website snippets have typechecking and canonical-format checks;
Markdown lint alone is not either check. Intentional parse-error fixtures may
be skipped for formatting, but crashes and other unexpected failures may not.

Kio-family file-kind parity is a cross-layer contract. Enumerate the source of truth in `kio-rs/src/file_kind.rs` and `KioFileKind` in `kio-rs/src/ast.rs`, then verify each file kind is covered by `kio fmt` routing/tests, `kio doc` `variant=KIND` parser tests, `specs/cli.md` / `specs/kiodoc.md` / `specs/style.md` where applicable, `kio debug tokens` plus `test-data/highlight-corpus/`, TextMate/tree-sitter grammars, LSP formatting tests, and VS Code extension fixtures. A hard-coded module/package subset in any of those surfaces is a finding unless the file kind is explicitly irrelevant to that surface and the reason follows from the surface boundary.

Walk the layers and look for behaviors that fall through:

- **Single-layer coverage on a behavior that warrants more.** A spec-anchored behavior exercised by exactly one hand-written golden (with no generative coverage) is fragile — the golden could be deleted in a refactor and the regression would be invisible to CI's generative half. Flag as a candidate for adding generative coverage.
- **Layer visibly silent on its concern.** Walk recent codegen-touching commits in both directions: a new language/runtime or public-interface path needs a cross-implementation end-to-end golden through a fixed runner protocol. A public-host fact the runner cannot naturally and independently demonstrate needs a `HOST_INTERFACE` emission; a durable artifact claim needs an `ARTIFACT_SHAPE` emission or an equivalent harness-owned global check; and a private invariant needs unit/mutation coverage. An emission duplicating runner evidence is misplaced, while evidence for a genuinely different claim does not discharge another layer.
- **Strategy ↔ corpus shape mismatch.** `TESTING.md`'s decision tree says "new error category → golden in the matching `<NN_>` bucket." If a recently-added category landed without a bucket golden, that's a strategy violation independent of whether the spec is covered.
- **POC corpus's unique coverage missing.** The POC corpus is the only place that exercises (a) `equiv` law discharge at library scale and (b) whole-library API ergonomics under `kio check` + `kio test` + per-backend run. If a recently-landed surface feature with a real algebraic identity (a new combinator, a new prelude-shape primitive) doesn't have a corresponding `equiv` block somewhere under `test-data/poc/`, the redundancy promise is partially missing for that feature — flag as a candidate POC addition.

Each finding here is "this should be covered by more than one layer; today it's covered by only one (or zero)." Distinct from § 1 (which asks whether a spec feature has any coverage at all) and from § 4 (which asks whether the generator's emission surface is complete). POC-corpus shape, header-comment, intrinsics, operator/fn/equiv counts, and demonstrative-`main` discipline live in [`audit-corpus`](../audit-corpus/SKILL.md)'s POC section, not here — this skill defers to it for the POC contract.

### Runner independence

The redundancy promise has a precondition the audit also enforces: the test
runner must be an **independent** checker of the emitted artifact, not a second
copy of the emitter's knowledge. A runner that reads `kio build` output to
learn the package's host declarations, signatures, or structural shapes is
*backwards coupling* — it re-derives what the emitter already decided, so
emitter↔runner agreement becomes tautological and an emitter drift can no
longer surface as a runner failure. The runner reconstructs the complete host
interface from the selected **named protocol** documented in
[`ci/infra/kio-test-runner-rs/README.md`](../../../ci/infra/kio-test-runner-rs/README.md);
the host compiler is the independent check that this fixed protocol contract
matches the emitted interface.

“From the protocol” means from the selected **named protocol itself**, not
from semantic metadata attached to an individual case. Any exact declaration
inventory needed to synthesize a typed host—including host-type module/name,
arity, role constraints, and the test host's chosen fixture
representation—belongs to that named protocol and is fixed for every case
that selects it. A case may select a protocol; it must not extend or repair the
protocol by passing a case-specific host-type inventory in `run.args`, another
sidecar, or ambient state. If two cases require different typed host
interfaces, sharpen or split the protocols (or use a genuinely compile-only
route) rather than making the runner adapt to each case. Both adaptive
directions are findings:

- **producer-derived adaptation** — reading generated source, comments,
  descriptors, reflection output, manifests, or interface declarations to
  discover the inventory or choose fixtures; and
- **case-derived adaptation** — accepting per-case semantic declarations or
  fixture choices that should instead be part of the named protocol.

Artifact addressing supplies the inputs to native loading. The harness may
supply the source package name and the target's configured namespace. The
runner may read documented native package-manager metadata, such as the Go
module path or Cabal package name, to declare a dependency in the ordinary
native build. Check that the selected addressing inputs do not change the
protocol's inventory or fixtures.

The runner crate reads no Kio source (`.kio` or `.pkg.kio`). It receives all
semantic interface facts from the protocol. Ordinary artifact loading and
generic content-addressed cache hashing remain allowed. Search
[`ci/infra/kio-test-runner-rs/src/`](../../../ci/infra/kio-test-runner-rs/src/)
for reads of known interface paths or retired manifest helpers.

```sh
grep -rnE 'host_descriptor|host_shape|host_api_from_descriptor_json|validate_against_manifest|read_crate_name|extract_shape_ident|find_host_shape_manifest|host_api_from_manifest' ci/infra/kio-test-runner-rs/src/
grep -rnE 'read_to_string|fs::read|\.join\("(Cargo\.toml|host\.rs|lib\.rs|shapes\.rs|ffi\.rs)"\)' ci/infra/kio-test-runner-rs/src/
```

Findings to flag:

- Any match naming `host_descriptor.json` / `host_shape.json` (the retired sidecars), or any of the deleted manifest helpers — a regression toward the old coupling.
- Any `fs::read` / `read_to_string` of `host.rs`, `lib.rs`, `shapes.rs`,
  `ffi.rs`, `Cargo.toml`, or another emitted interface/manifest/source file to
  discover declarations, signatures, shapes, or fixtures. A read of native
  dependency metadata has the limited loading purpose described above.
- Any generated comment, associated-type/member declaration, or other emitted
  interface fragment used to discover a typed host declaration inventory,
  recover its arity/role, or select the runner's fixture representation.
- Any `run.args`, sidecar, or environment input through which one case adds
  host types or fixture choices to a named protocol. The protocol inventory
  itself is the authority; a case selects it whole.

Some reads are **not** findings, by their nature:

- The JS runner reads the emitted `*.js` package module because that module *is* the executable it evaluates (analogous to rustc reading `lib.rs` as the crate root).
- The Rust runner's rlib cache hashes the emitted `src/` tree generically to key its build cache (`collect_crate_files` in `rust/rlib_cache/key.rs`): a content-addressed cache key, not interface introspection — it walks `src/` and reads whatever is there, never naming `lib.rs` / `shapes.rs` / `ffi.rs` / `host.rs` to learn the interface, and it forces a fixed `--crate-name` so it needs no `Cargo.toml` read.
- The Rust runner passes `src/lib.rs` to rustc as the crate root (`do_rustc_rlib` in `rust/rlib_cache/mod.rs`): handing the compile root to the compiler, not an `fs::read` of build output.

Referencing an emitted shape through the `ffi` boundary-alias module
(`crate::ffi::env|exp::…`) is likewise fine — that is a stable published name,
not a scrape of structural spellings. A grep hit is a finding only when the
runner itself reads a build-output file to learn semantic interface or
identity facts, distinct from compilation, execution, and generic cache
hashing.

Emission independence is the complementary check. A `HOST_INTERFACE` case has
one fixed checked-in `host/` authored from `specs/backends/<backend>.md`; it
does not generate, extract, or repair that host by reading the current output.
The ordinary host compiler/runtime may import, compile, link, or load the
generated public artifact. An `ARTIFACT_SHAPE` case may inspect the output, but
only to assert the exact public-spec or recorded-measurement fact named by its
`# SUBJECT:` / optional `# CONTRACT:` header. It must not pin private helper
names, formatting, or declaration order. Verify exactly one empty marker per
case, `host/` required only for `HOST_INTERFACE`, and no marker registry.

## 7. Execution scope and evidence

Reuse relevant receipts after checking their source identity, selected cases,
implementations, assertions, and outcome. A missing or stale receipt is an
evidence gap, not permission to launch every suite. Before any execution, read
[`ai/topics/local-ci.md`](../../topics/local-ci.md), honor the user's execution
scope, and identify the smallest check that can answer the concrete question.

- Use anchored exact case selectors for focused golden runs. New or
  behaviorally edited goldens require `--all-impls --all-cases` for those
  exact cases unless inherently single-implementation; selecting all
  implementations does not authorize selecting all cases.
- Scope emissions and generator probes to the specific evidence gap using the
  harness's documented controls. A bounded run supports only its measured
  scope; it does not prove corpus-wide absence or completeness.
- When broad integration is authorized, use `kio-ci test run --sample-impls` as the
  baseline gate. Retain its normal dynamic-Prime sampling unless the concrete
  shared-execution risk requires full dynamic coverage under the local-CI
  policy. Neither this audit nor `--all-cases` is a blanket requirement to run
  the whole corpus dynamically or across every backend.
- Before an effectively corpus-wide full implementation matrix, aggregate the
  scope across commands, explain why sampling plus exact representatives is
  insufficient, and obtain explicit user direction. Splitting commands does
  not bypass that checkpoint.

Report executed failures separately from missing coverage and unexecuted
checks. Never describe an inspected test or planned run as passing evidence.

## 8. Backend consistency

For generation baselines, check the logical backend/baseline identities and the
shared named-environment mapping without duplicating exact provisioning pins.
Verify one latest environment per implementation, a lower pin at each floor,
and an upper pin at each explicit ceiling or the shared latest otherwise.
Inspect actual commands and replay logs. Backend selection must be independent
of version count. Each chosen backend exercises every applicable baseline.
Test `any` with both PATH and mise candidates, including out-of-range tools,
`sample` with a missing pin and a strict pool, and `both` with identical pins.
Check the executed version against the logged choice. Exercise a broken
helper ahead of a working installation and a conflicting inherited environment.
Verify the worker uses the selected tools on both routes without another probe.
Treat spaces, quotes and shell syntax in discovered paths as literal data.
Selector-subject cases retain their source; fixture rewriting cannot repair an
invalid selector or replace a fixed-baseline regression. Verify that the same host source runs against fresh output on each
selected lower and upper endpoint. Check the actual results of its assertions.
Check that relocated baseline inputs retain file-link contents and non-file-link
resolution, leave source targets untouched, and do not traverse directory links.
QuickJS runner execution is not Node endpoint evidence, and a TypeScript checker
selection counts only where that checker actually runs. Historical patch
witnesses establish those patches, not every earlier patch in the promised line.

Kio commits to identical semantics across configured backends: a case that builds for `target js` and `target rust` must run with identical observable behavior under both. The audit catches places this commitment isn't being honored:

- **Cases whose backend build or runner path declares only one backend.** A golden is cross-implementation language/diagnostic/runtime evidence; backend-specific generated-file inspection or native host compilation is never a reason for a single-backend golden and must move to `test-data/emissions/<backend>/`. Apply this check to cases that load an artifact, run a backend adapter, or otherwise make a backend claim. A compiler/front-end/CLI case is inherently implementation-level rather than backend evidence when it uses no target at all, or uses one representative routing target only to reach a shared compiler phase or debug probe and neither consumes the generated artifact nor asserts backend behavior; a Kio'-phase case may likewise be inherently tied to that explicit phase target. Verify that classification from the actual script and assertions instead of multiplying the identical compiler command across backend rows. For the remaining `00_success/` goldens whose build block omits a backend, classify each as (a) impossible-and-three-site-cited (admissible for an already-shipping backend), (b) misplaced generated-host evidence (move to emissions), or (c) emitter bug (add the backend once fixed). A `run.sh` comment alone is not a caveat, and a caveated new backend does not pass normal `add-backend` acceptance.
- **Per-backend carve-outs in the check pipeline.** Look for a shared assertion that silently returns success for some targets. Follow the selected target through the entire check, including the Kio′ round trip. Require a documented reason for each exclusion.
- **Per-backend behavioral divergence.** A case that produces different stdout/stderr/exit under different `target=` impls violates the consistency commitment. The harness's divergent-cases table at end-of-run surfaces this; any divergent case is a finding (either the case is genuinely backend-specific and should declare only one backend, or one emitter is wrong).
- **Runner text encoding.** Compare redirected non-ASCII output under the C locale with the same expected UTF-8 bytes. Exercise both single-package and coexistence drivers when their output paths differ. A runtime can choose ASCII for a pipe even when source files use UTF-8. Include host tools whose redirected diagnostics contain Unicode, such as Haddock in the Haskell documentation case. For protocols that read ASCII lines, pipe valid input and non-ASCII input under the C locale. Use `exec_read_ascii_line_stdin` to check empty lines, a final line without LF and EOF. A single CR immediately before LF belongs to the terminator. Preserve every other CR. Verify that the runner reports the expected non-ASCII error before a locale decoder can fail.
- **Per-backend FFI surface parity.** When `specs/backends/<lang>.md` names an FFI shape (polymorphic host function, higher-rank parameter, existential, brand-based HKT, …), every applicable configured backend needs the cross-implementation runtime/public-interface golden through a fixed independent runner. Add backend-local `HOST_INTERFACE` evidence only for a public-host fact that runner cannot naturally demonstrate; redundant emission evidence is a placement finding. A missing runtime backend is admissible only under the required three-site caveat, and a backend-first emission never excuses it.
- **Runner-protocol parity.** Walk the exhaustive `RunnerProtocol::ALL` in
  [`protocol.rs`](../../../ci/infra/kio-test-runner-rs/src/shared/protocol.rs).
  Check both directions between `name` and `parse`, including accepted names
  outside the catalogue. Every name must resolve to one distinct complete
  `contract`. Verify the qualified host-type and host-function identities,
  signatures, fixtures, driver and execution mode. Compare the
  [runner README](../../../ci/infra/kio-test-runner-rs/README.md) with the
  registry. Every documented name must resolve and each family or distinct
  roundtrip must be explained. The registry owns the complete list of narrow
  variants. Check every `ffi_*` selection, including custom `run.sh` scripts.
  Cases select the complete protocol. Reject extra contract data supplied
  through case metadata or artifact inspection. For each `SKIP_KIO_PRIME_RUN`,
  check the marker or case explanation against the current command. Replay
  doubtful exclusions with `kio-prime` and the case's own assertions.
- **Canonical-host-fn index parity.** [`ci/infra/kio-test-runner-rs/README.md`](../../../ci/infra/kio-test-runner-rs/README.md) lists the canonical host-fn shapes the test runners provide default bodies for. The index mirrors `CanonicalKind` in [`ci/infra/kio-test-runner-rs/src/shared/canonical.rs`](../../../ci/infra/kio-test-runner-rs/src/shared/canonical.rs). Walk both and assert one row per variant — a variant in source without a README row, or a README row without a backing variant, is drift. Compare signatures with the variant comments, accounting for the documented common `host` prefix and Markdown table escapes.

For each finding, cite the file and explain whether the gap is a corpus-authoring choice (case is genuinely backend-specific), an emitter gap (one backend can't reach what the other can), or a check-pipeline asymmetry.

## Optional reports

Check the [report procedures](../audit-reports/SKILL.md#check-feasibility)
against the current test layout, `kio-ci` and recent results. Look for
missing workloads, time limits that expire during setup, or a successful
exit with too little evidence. Verify that changed requirements reached
the harness, its tests and agent guidance. Use saved evidence for this
review. Running the reports remains opt-in.

## How to report

Group findings into:

1. **Spec features without test coverage** — the most important; user-visible commitments unexercised.
2. **Golden / emission hygiene violations** — implementation-internal golden names, direct golden-owned host-artifact handling, adaptive hosts, invalid markers, or incidental `ARTIFACT_SHAPE` assertions.
3. **Test misplacement** — case in the wrong layer per TESTING.md, including generated-host evidence in goldens or private invariants in emissions.
4. **Generator drift** — `kio-gen-rs` and `grammar.md` out of sync.
5. **kio-prime gate failures** — cases marked `IS_KIO_PRIME` that contain surface-only forms or fail under `kio-prime`.
6. **Single-layer coverage / strategy redundancy gaps** — behaviors that should be covered by multiple layers but aren't, language/runtime paths the cross-implementation runner isn't exercising, missing independent public-host evidence, or decision-tree-mandated coverage that was skipped. Emissions never close runtime coverage gaps.
7. **Backend inconsistency** — cases declaring only some of the backends they could portably support; per-backend carve-outs in the check pipeline; divergent stdout/stderr/exit across `target=` impls.
8. **Test-suite failures and reliability** — concrete failing cases, flaky timing or synchronization assertions, and hidden nondeterminism.

For each finding, cite the spec section or test path.

**Default: report only.** If invoked with a fix-it directive, follow [`ai/topics/audit-fix-mode.md`](../../topics/audit-fix-mode.md).
