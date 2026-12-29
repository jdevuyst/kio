---
name: audit-backend-completeness
description: Verify every spec-admitted value shape, polymorphic application stage, and deep recursive stack-safety witness is runtime-exercised on every backend — each boundary cell and internal witness actually runs; impossibilities remain visible caveats, and build-only / absent / stubbed cells are findings
allowed-tools: Read, Grep, Glob, Bash
---

# Per-backend completeness audit

AGENTS.md § Universal rules — Per-backend limitations: only the genuinely impossible, mutual-cited says a backend must implement **every** spec- and IR-admitted feature its host language can express, and that *the absence of a golden exercising a shape is not license to skip, stub, or silently identity-pass it — an unexercised shape is undetected, not unsupported, so the missing golden is itself the bug (write it).* The signal-based sweeps key off something written down: [`audit-partial-implementations`](../audit-partial-implementations/SKILL.md) keys off a comment phrase / error arm / `allow(dead_code)`, [`audit-spec-drift`](../audit-spec-drift/SKILL.md) § 7 keys off a carve-out paragraph, [`audit-corpus`](../audit-corpus/SKILL.md) keys off a deleted or per-backend-opted-out golden. **None of them fires on a shape that is simply absent from the corpus on a backend** — a shape that compiles, never crosses the boundary at runtime on that backend, and carries no comment, no error arm, no carve-out. That is the gap this audit closes.

The discipline is structural: enumerate the spec-admitted shape axes, cross them with the shipping backends and the two host-boundary directions, and for **each cell** demand a golden that **actually runs** the shape across the boundary on that backend. Separately, require the internal polymorphic application-stage and recursive control-flow stack-safety witnesses in § 4 for every backend. A mutual-cited genuine impossibility is recorded as an explicit caveat, not as a green cell. A cell or internal witness that is build-only (`kio check` / `construct-only`, no runtime crossing), absent, or stubbed — with no valid impossibility classification — is a finding. `test-data/emissions/` may independently prove a public facade or durable artifact fact, but it never satisfies or upgrades a runtime cell. This is the audit analogue of "an unexercised shape is the missing-golden bug": the audit makes *undetected* visible.

This is a **completeness** discipline, not a soundness one (like [`audit-partial-implementations`](../audit-partial-implementations/SKILL.md) § 7's evaluator framing). A missing cell never produces wrong output — it produces *no* output, so nothing fails loudly. The danger is exactly that silence: a shape that a backend cannot actually emit ships green because no golden ever asks it to, and the gap is discovered only by someone investigating by hand. The matrix is the systematic guarantee that replaces "we happen to know."

Read before starting: AGENTS.md § Universal rules — Per-backend limitations: only the genuinely impossible, mutual-cited, § Backend decisions propagate by semantic applicability, and § Bugs surface; never hide them; [`specs/backends/README.md`](../../../specs/backends/README.md) §§ Language families, Structural FFI shape conventions, Higher-kinded types, Polymorphic newtype payloads; [`ai/topics/emit.md`](../../topics/emit.md) § The escape hatch (the impossibility standard), § Decision record and propagation gate, and § Runtime model (the internal-vs-boundary-crossing distinction); and the protocol catalogue in [`ci/infra/kio-test-runner-rs/README.md`](../../../ci/infra/kio-test-runner-rs/README.md) (§§ The protocol model, Exact main protocols, Roundtrip protocols). Use `kio debug baselines` to identify the shipping hosts. Check for omissions in either direction against the family table in `specs/backends/README.md`. For each host, verify that the [backend proof obligations](../../topics/emit.md#backend-proof-obligations) cover its applicable paths and modes. Check each new obligation against all those hosts.

Check [host version support](../../topics/specs.md#host-version-support)
against the changes to generation baselines, supported host versions
and emitter or fixture workarounds. Flag any that lack explicit approval.
Verify both the approved behavior and the absence of rejected alternatives
in the compiler, editor, docs and tests.

## 1. Enumerate the spec-admitted shape axes

The rows of the matrix are the value shapes / type-formers Kio admits at the FFI boundary. Ground each in `specs/`, not in a hardcoded list — when the spec gains a shape, this enumeration grows with it. The current axes and their spec anchors:

| Shape axis | Spec anchor | What crosses |
| --- | --- | --- |
| **Scalars / role types** | `specs/language.md` § The host boundary (role-assigned host types: the sized numerics, `bool`, `str`); `specs/backends/README.md` § 8 Host-trait descriptor (role-binding layer) | Atomic host-owned values — `I32`/`I64`/…/`U128`, `F32`/`F64`, `String`, `Bool`, wide ints |
| **Product** (`&`) | `specs/language.md` § Anonymous sum and product types; `specs/backends/README.md` § Structural FFI shape conventions, § The right-spine walk | A right-spine-walked n-slot product value |
| **Sum** (`\|`) | `specs/language.md` § Anonymous sum and product types; `specs/backends/README.md` § The right-spine walk | A single-keyed n-slot sum value (which arm) |
| **Newtype** | `specs/prime.md` § The `newtype` primitive; `specs/language.md` § Type declarations, § Nominal fields and row-typed records | A nominally-distinct payload through its fixed constructor/projector, including entries of unified type declarations |
| **Closure / function value** | `specs/backends/README.md` § 2 Type erasure at the FFI, § Function-type FFI canonicalization; `specs/language.md` § Function types, § Type parameters (curry-layer rule) | Exercise host-supplied and package-supplied callbacks. Check concrete and type-variable argument and result legs. In `ffi_export_poly_callback` the host passes closures to `apply_via` at two instantiations. In `ffi_host_rankn_roundtrip` the host specializes and calls the package's polymorphic function. Check callbacks in product and sum slots using the slot's call shape (`ffi_export_callable_slots_roundtrip`). Keep internal applications such as `exec_host_closure_type_param_leg` and `exec_fn_value_in_product_slot` separate from these crossings. |
| **Multi-group / curried closure** | `specs/backends/README.md` § Function-type FFI canonicalization ("curried multi-layer functions stay curried"); `specs/language.md` § Type parameters | A curried `A -> B -> C` value whose curry layers stay distinct at the boundary, vs. a right-folded product-domain group |
| **Rank-N polymorphism** | `specs/language.md` § Type parameters; `specs/backends/README.md` § Function-type FFI canonicalization, § Polymorphic newtype payloads | The recipient of a polymorphic value applies its binders in order and uses the result. Check the stages and their effects (§ 4) through the documented host interface, whether it uses native type application, typed selectors or stages with erased type arguments. |
| **Existential** | `specs/prime.md` § Existential introduction and elimination; `specs/language.md` § Existential type binders; `specs/language.md` § The host boundary (opaque `host type`) | A host and Kio each supply an existential-bearing nominal value for the other side to open. Observe the reader consuming the matching hidden payload in each direction. Track an opaque host type (`host type Token;`) separately. |
| **Host-owned generic type** | `specs/language.md` § The host boundary; `specs/backends/README.md` § 8 Host-trait descriptor | A host-supplied parametric type carrier — `host type Array[T];`, `host type Box[T];` |
| **HKT carrier** (`F[A]` for `[*F]`) | `specs/prime.md` § Higher-kinded types; `specs/backends/README.md` § Higher-kinded types, § Generic substitution and opaque constructors | A value of `F[A]` crosses a host parameter or result, including when the host supplies the constructor. Check that substituting a concrete constructor preserves the application. Record uses confined to Kio separately (§ 4). |
| **Functor / monad dictionary** | `specs/language.md` § Higher-kinded types, § The `derive` macro; `specs/backends/README.md` § Polymorphic newtype payloads | The `type { Monad[*F]: [A][B](F[A] & (A -> F[B])) -> F[B] }` dictionary value (`Monad.mk`/`Monad.get`, `Functor.mk`/`Functor.get`) — an ordinary `fn`-parameter value, **never a host typeclass instance, on every backend** |

Host-representation injectivity is not another runtime-matrix axis. The
scalar / opaque-host row requires values of exact declarations to cross; it
does not require distinct host representations or a new runtime golden solely
to prove that two declaration entries may share one representation. Check
that admissibility with the fixed runner's public-interface evidence and, only
when it cannot naturally demonstrate the fact, a facade-appropriate
`HOST_INTERFACE` emission; unit/mutation or spec evidence may also apply in
`audit-spec-drift` and `audit-runner-host-fidelity`.

The HKT axis splits into two distinct cells that must not be conflated — this is the load-bearing distinction the audit exists to keep honest:

- **HKT-internal** — the package constructs and consumes a dictionary or a value of an applied constructor within Kio, for example in a `do` block or transformer stack. Identify the carrier each backend uses from its [higher-kinded type contract](../../../specs/backends/README.md#higher-kinded-types). A host call elsewhere in the program provides evidence only for the values that cross that call.
- **HKT-boundary** — a host-boundary signature whose **parameter or return type is itself a Functor/Monad dictionary** (or a higher-kinded carrier as a typed boundary shape), so the dictionary value crosses the host boundary. These ordinary values are not host typeclass instances, but that distinction grants no exemption for admitted signatures. `ffi_host_functor_dict_roundtrip` (protocol `host-functor-dict-roundtrip`) exercises a `Functor[*F]` dictionary as both parameter and return of `round_functor`; inspect the actual legs and owners under § 2. An uncovered admitted HKT-boundary shape is a coverage finding under the same completeness rule as every other shape.

For each host, check the [sum dispatch evidence](../../topics/emit.md#backend-proof-obligations)
alongside the sum crossing cases. A trace must distinguish the selected
handler, the payload and when the handler factories run. Credit this as
execution evidence only for the paths that the case actually crosses.

When a witness supplies a host implementation or names an exported type,
route its public spellings through the [caller review](../audit-backend-family-conformance/SKILL.md#3-human-usable-host-facade).
A runner can reproduce an awkward spelling exactly and pass every call.

For each callable adapter follow the [slot proof](../../../verification/lean/KioSurface/Backend.md#how-the-argument-slots-reach-the-body)
through the actual binder and wrapper. Distinguish an empty source list,
a synthesized unit and a visible unit. Check the final product, including
a product substituted for a variable. Compare the extracted planner and
validator with the proof examples. A displaced range or changed adapter
must fail even if the native types coincide.

For backends with host checks, compare checked domains with the ordinary
native argument list using the [stage proof](../../../verification/lean/KioSurface/BackendDomains.lean).
Include type stages, an omitted unit argument, a retained unit argument
and a final product. Make a bad nested field fail at its actual position
in each supported host.

For nominal values check the [capability proof](../../../verification/lean/KioSurface/Backend.md#which-newtype-operations-a-host-can-use)
and the extracted bridge inventory. Trace ordinary construction, field
access, projection and conversion for each exposed representation. Check a
valid host use before crediting rejection of the opposite operation. Keep
same-leaf owners distinct and confirm that scoped members stay private.

## 2. Enumerate the backend × direction columns

The columns are `(backend × direction)`:

- **Backends** — the shipping backend list from `specs/backends/README.md` § Backend pages. Read it at run time; do not hardcode. Record each backend independently. Group rows only after applicability, result, and evidence agree; family membership alone never discharges a cell or an impossibility claim.
- **Call kinds** — retain env/export as headline columns (`specs/backends/README.md` § 8 Host-trait descriptor; `specs/package.md` § The bridge block), but they name the call, not the value's conversion direction:
  - **env** — Kio calls a `host fn`: arguments move Kio→host; results move host→Kio.
  - **export** — the host calls a `pub` item: arguments move host→Kio; results move Kio→host.

A shape's coverage is per `(shape, backend, call kind)` with explicit applicable argument/result legs. An argument pass never automatically proves its result leg. Record each leg's semantic conversion owner, origin and actual consuming sink. Distinguish host-created from Kio-created values, concrete recovery through generics/opaque storage, direct/helper use and later callback invocation where they exercise distinct applicable behavior, following [`emit.md` § Conversion placement and cost](../../topics/emit.md#conversion-placement-and-cost). An unchanged echo is transport evidence, not evidence of concrete recovery or computation.

Require independent witnesses for distinct applicable owners or behaviors, not a Cartesian product of every shape and context. Reuse one witness for equivalent shared-owner paths with an explicit equivalence justification; record each backend's applicability and realization independently. A headline cell is green only after every applicable leg/owner is discharged. Mark a leg not applicable only for a genuinely meaningless occurrence or an explicit spec exclusion, citing why; absence of a separately enumerated example is not an exclusion. Below, `direction` in matrix coordinates means this annotated call-kind column.

## 3. Define the per-cell check and the fail condition

For each `(shape, backend, direction)` cell, the cell is **green** iff it is runtime-exercised:

**Runtime-exercised** — there is a golden (or POC case) that **actually runs** the shape across that direction's boundary on that backend. "Actually runs" is the hard part of the definition:

- The golden's `build { ... }` block lists that backend, **and**
- the case is driven by a protocol that *runs the emitted artifact* — `empty-main`, another main protocol, or a roundtrip protocol that calls an export (per `ci/infra/kio-test-runner-rs/README.md`). It is **not** `construct-only` and **not** a `kio check` / build-only golden (e.g. the `40_build_error/` and `14_type_error/` buckets, or a `00_success` golden with no runtime `run.args`/`run.sh` driver). Construct-only proves the *shape compiles*; it does not prove the *value crosses at runtime*.
- The protocol actually exercises the claimed leg and consuming sink under § 2. A roundtrip counts only for its demonstrated transport/conversion/consumption; a canonical env merely containing a shape does not prove its invocation. Empty-host `main` execution can prove internal witnesses but not an arbitrary non-Unit host-boundary crossing.
- An emission case does not count, even when its fixed host compiles, links, loads, or calls the artifact. Emissions answer whether the generated public interface is independently usable or whether a durable filesystem fact holds; they do not provide cross-implementation language/runtime semantics and cannot turn build-only or absent runtime evidence green.

**Justified impossibility (`I`)** — a non-green cell may be classified as a concrete known caveat only when the host language genuinely cannot express it and the impossibility is stated in matching top banners in `specs/backends/<lang>.md` and `docs/hosts/<lang>.md`, with the detailed spec section named at the emitter degradation site. The impossibility standard is `ai/topics/emit.md` § The escape hatch — genuinely impossible only when the host has *no* escape hatch (no `unsafe`, no FFI, no unchecked cast). Discharge each claimed impossibility (§ 5). An `I` cell keeps the backend visibly caveated; it does not count as green and cannot pass normal `add-backend` acceptance.

**A cell that is neither runtime-exercised nor a valid, visibly bannered impossibility is a finding.** The three failing sub-shapes:

- **Build-only** — a golden exists and lists the backend, but runs `construct-only` or is `kio check`-only. The shape compiles but never crosses at runtime. Fix: drive it with a runtime protocol (add `--protocol` to `run.args`, or write a roundtrip).
- **Absent** — no golden exercises the shape on that backend at all. Fix: write the golden, with the backend in its `build { ... }` block and a protocol that crosses the shape.
- **Stubbed / silently identity-passed** — the shape reaches the emitter but is routed to an error stub, an identity pass-through, or a universal catch-all that no runtime golden distinguishes from a correct emission. (The `Custom` canonical error-stub — the backend's canonical failing construct, e.g. rust's `panic!` or js's `throw` — is the *correct* shape for a genuinely-uncalled user host fn; it is a finding only when it stands in for a shape a golden *should* cross but doesn't.) Cross-ref [`audit-partial-implementations`](../audit-partial-implementations/SKILL.md) § 6.

The fail condition is deliberately symmetric with the universal rule it enforces: a missing golden is not a neutral absence, it is the bug. The audit does not accept "this shape isn't exercised on backend X, but it probably works" — that *probably* is precisely the undetected state.

For an omitted or replaced host operation, check the
[decision rule](../../topics/emit.md#new-assumptions-about-a-host). Require a real client,
a control that detects the lost check or binding and any relevant lifetime
or effect observations. If full invocation is impossible, still exercise each
reachable prefix and the resulting function value. Keep the evidence for
those observations separate from claims about runtime invocation.

## 4. The internal-vs-boundary-crossing distinction (do not conflate)

A history-only compatibility stub is neither a live environment cell nor
runtime coverage. Do not count its declaration or direct host-side trapping
call as evidence for a boundary occurrence; any package dispatch to it is a
contract failure, not a covered cell.

A frequent false alarm — and the one a stray `(deferred)` comment can manufacture — is confusing **HKT-internal** coverage with **HKT-boundary** coverage. The audit must keep them as separate cells:

- The HKT-internal cell is covered when a golden builds and runs a higher-kinded program (a functor/monad dictionary, a `do`-block, a transformer stack) on the backend — the dictionary threads through *package code*. This is covered broadly today (`exec_functor_*`, `exec_monad_*`, `exec_do_block_*`, `exec_derive_transformer_stack`, the `poc/hkt` and `poc/dict` cases), on all shipping backends.
- The HKT-boundary cell is covered only when a host-fn or export parameter/result actually crosses a dictionary / higher-kinded typed shape. **Inspect signatures and the executing driver**, not the word "monad" in a golden name. A golden named `exec_monad_dictionary` whose only crossing is `print(String) -> .` covers HKT-**internal**, not HKT-boundary — the dictionary is built and projected internally and only `String` scalars cross.

Use a scan to find candidates, then inspect host-fn/export signatures and the
actual call sites, driver and consuming assertions. For example:

```sh
# HKT/dictionary cases:
ls test-data/goldens/00_success/ | grep -iE 'monad|functor|dict|hkt|do_block|transformer|brand|carrier|app_'
# For each, does a host fn cross a dictionary / higher-kinded typed shape?
grep -rhnE 'host fn .*(Monad|Functor)\(|host fn .*-> *(Monad|Functor)\b' test-data/goldens test-data/poc
# Hits are candidates, not runtime proof; also inspect aliases, carrier
# applications and export signatures that this simple pattern can miss.
```

An admitted HKT-boundary signature has no special coverage exemption. Missing execution evidence is a completeness finding, not by itself a reproduced wrong-result defect; that evidence-versus-behavior distinction applies uniformly to every shape. `ffi_host_functor_dict_roundtrip` supplies existing dictionary crossing evidence, not permission to leave another applicable occurrence uncovered.

### Polymorphic application-stage runtime witness

The boundary matrix does not by itself prove that an erased body retained the
ordered application tree of an internal polymorphic value. For every shipping
backend, also identify running corpus evidence for all four shapes below:

1. **Adjacent direct binders** — a direct call with two or more adjacent type
   arguments advances the same number of unary `Forall` binders before its
   value arguments.
2. **Returned or computed polymorphism** — applying a singular
   `LowTypeApplication` to a value produced by an expression advances that
   returned callable rather than being folded into an unrelated direct call.
3. **Adjacent first-class binders** — applying two or more consecutive
   `LowTypeApplication` nodes to one returned, computed, or otherwise escaped
   value preserves and consumes each semantic binder/application boundary
   exactly once under the occurrence's applicable contract. The witness must
   distinguish preservation from dropping, reordering, or duplication without
   assuming one runtime call per binder.
4. **Observable boundary order** — observable work that produces a later
   polymorphic or value-call stage completes before that later application and
   its value arguments. The witness must distinguish correct order from a
   flattened callable.

One focused case may cover more than one shape, but build-only or
construct-only evidence does not count. Check each occurrence's emitted
realization as well as the runtime result. Host type abstractions, callable
stages, erased wrappers, and compaction are evidence to inspect, not outcomes
inferred from family or body representation. The realization must preserve the
current applicable facade and every semantic binder/application boundary.
Missing evidence is a completeness finding and calls for a focused runtime
golden, not an inferred claim from the emitter source.

Keep internal application-stage evidence separate from host-supplied and
host-consumed callable stages. Boundary evidence must exercise the applicable
incoming/outgoing owner and subsequent invocation; an internal staged call
alone cannot discharge a host conversion seam. Reuse shared-owner evidence
under § 2 rather than require duplicate fixtures for identical behavior.

### Lazy-target demand coverage

For applicable lazy hosts or representations, apply
[Strict evaluation on lazy targets](../../topics/emit.md#strict-evaluation-on-lazy-targets)
to internal computation and facade occurrences. Inventory demand boundaries
separately from effect traces; report missing pure-data retention evidence and
confirmed deferred-work defects separately. One forced outer constructor does
not establish evaluated payloads or fields.

### Generated sequential call-depth witness

For every backend, identify bounded runtime evidence for ordinary binding and
expression sequences, separate from explicit recursion. Inspect its realization
for an unnecessary retained call frame per binding or sequenced expression;
follow [Generated call depth](../../topics/emit.md#generated-call-depth) for
scope/effect controls, runtime configuration, peer applicability and causal
guards. A fixed-depth pass does not discharge an unexamined growth mechanism.
Report missing evidence and demonstrated overflow separately.

Include adapters and elaborator-generated continuations in the inspection,
but distinguish semantic call nesting from administrative frames. Do not
require arbitrary bind functions to be flattened or assume their continuation
runs exactly once. Reuse shared-owner evidence without substituting it for each
backend's applicable execution evidence.

### Recursive control-flow stack-safety runtime witness

The boundary matrix and polymorphic-stage witness do not prove that lowering
or emission preserves constant-host-stack tail recursion. For every shipping
backend, identify a running deep finite `rec(loop)` case whose state carries a
structured/product value and a continuation or other function-valued slot
through an elaborated branch. The runtime must complete without host-stack
growth proportional to the number of `Continue` iterations.

Pair that runtime evidence with a causal guard at the narrowest shared or
backend-local adaptation layer. A tail `Continue` that projects and reinserts
the exact carried function value already in the destination slot
representation, with no pending semantic conversion, must keep that value
without nesting another adapter. The guard must also prove all three
nonidentity boundaries: a same-ABI edge with real argument, result, nominal,
evaluation, or continuation conversion; a genuinely different function ABI;
and genuine pending continuation work such as `recur(cont)`.

The runtime evidence records one exact program, fixed iteration count,
expected structured result, and failure mode. It is causal only when that same
input runs GREEN on every backend. For each semantically distinct adaptation
owner or realization, the evidence is causal only when the input reaches
execution and fails from wrapper or host-frame growth with the wrapper-growing
behavior restored, then passes after restoration of the identity path; a
compile or setup failure earns no RED credit. One shared-layer
RED/restored-GREEN pair covers all consumers of that layer; each backend-local
owner requires its own pair. Backend-family labels and a passing shallow
recursion case are not evidence for this property. Missing runtime or causal
evidence is a completeness finding even when every boundary-shape cell is
green.

## 5. Discharge procedure — how an auditor verifies each cell

The matrix is built and discharged mechanically-then-manually, exactly as the carve-out discharges in [`audit-spec-drift`](../audit-spec-drift/SKILL.md) § 7:

1. **Build the row labels** from § 1 (re-read the spec anchors; add any new shape the spec admits).
2. **Build the column labels** from `specs/backends/README.md` § Backend pages × the two directions.
3. **For each runtime golden**, record which `(shape, backend, direction)` cells it covers. Mechanically:
   - Enumerate the runtime goldens: `00_success` cases with a runtime `run.args`/`run.sh` (including `empty-main`, another main protocol, a testapi protocol, or a roundtrip) — exclude `construct-only` and `kio check`-only cases. Confirm execution and the actual assertion by reading the driver; names alone do not establish crossing coverage.
   - For each, read its `build { ... }` target list (`grep -oE 'target [a-z_-]+'` on the `*.pkg.kio`) and its protocol. The protocol determines which shape crosses and in which direction (the roundtrip table in `ci/infra/kio-test-runner-rs/README.md` § Roundtrip protocols maps each protocol to the shape it exercises; the tier table maps each tier to its env).
   - **Flag any runtime golden whose `build { ... }` omits a backend** that the shape's other goldens cover — a per-backend opt-out is the build-only/absent condition by another name (cross-ref [`audit-corpus`](../audit-corpus/SKILL.md) §§ 1–3).
   - Keep `test-data/emissions/` out of this enumeration. Record relevant emission evidence in a supplemental note, never in the runtime matrix cell.
4. **Mark each cell** green (runtime-exercised, citing the golden + protocol), caveated-impossible (citing both banners, the spec/emitter mutual-cite, and the discharge), or **red** (no runtime golden, no valid caveat).
5. **For each red cell, force the discharge question** — is the shape *runtime-exercisable on that host* (escape hatch present, `ai/topics/emit.md` § The escape hatch)? If yes, the red cell is a **finding**: the missing golden is the bug. If the host genuinely cannot express it (no escape hatch), classify it as `I` only after adding the matching concrete banners and spec/emitter mutual-cite; the backend remains caveated rather than green.
6. **For each claimed-impossible (already-carve-out'd) cell, re-discharge the impossibility** against the escape-hatch standard exactly as `audit-spec-drift` § 7 step 2 — a false-impossibility carve-out passes every signal sweep; only the manual discharge catches it. A `fixable` verdict is a finding even with the mutual-cite intact.
7. **Record evidence limits uniformly.** An uncovered admitted cell is a completeness finding and blocks acceptance; distinguish that missing evidence from a demonstrated implementation failure. Annotate all applicable legs/owners from § 2, crediting only what the case consumes and asserts. No HKT-specific or unenumerated-example exemption applies.
8. **Discharge the application-stage witness** from § 4 for every backend.
   Record the running case(s), the four shapes they distinguish, and the
   occurrence-appropriate emitted realization. A green boundary-shape cell does
   not excuse a missing internal-stage witness.
9. **Discharge the recursive stack-safety witness** from § 4 for every backend.
   Record the exact running case, iteration count, expected result, and restored
   GREEN on every backend. Per semantically distinct adaptation owner or
   realization, record the executing wrapper-growth RED and restored GREEN plus
   the exact-carried-representation/no-wrapper causal guard; one shared-layer
   pair covers its consumers, while each backend-local owner requires its own
   pair. Include same-ABI real-conversion, different-ABI, and
   genuine-pending-work controls. A shallow pass or compile/setup RED does not
   discharge the cohort.

The recorded matrix (the § How to report table) is the artifact. It is re-derivable each run; it is not checked in.

## 6. How `/add-backend` gates on this audit

This audit is the hard gate in the backend-completion contract: **a backend is not done until its column is fully green.** When the [`add-backend`](../add-backend/SKILL.md) skill prepares a new backend, it runs `audit-backend-completeness` as the final acceptance step and treats any red or `I` cell in the new backend's column as a blocking failure — the same status as a failing golden. Concretely, `/add-backend`'s definition-of-done includes:

- Every shape axis (§ 1) has a runtime-exercising golden whose `build { ... }` block lists the new backend and whose protocol crosses the shape in each applicable direction (§ 2). For most shapes the existing `ffi_` / `exec_` goldens already list every backend, so adding a backend means adding it to those `build { ... }` blocks and making the emitter pass — not writing new goldens. A shape with **no** existing runtime golden on any backend is a corpus gap the new backend surfaces; write the golden (it benefits every backend).
- Backend-first `HOST_INTERFACE` / `ARTIFACT_SHAPE` cases remain separate acceptance evidence. They cannot compensate for any red, build-only, or absent runtime cell.
- If the new host genuinely cannot express a shape, stop and surface that caveat to the user before landing. A correctly bannered and discharged impossibility remains an `I` cell; normal acceptance does not turn it green.
- The new backend's column has **no** build-only, absent, stubbed, or `I` cells. Every applicable admitted cell and its legs/owners must be green.
- The new backend has a green polymorphic application-stage runtime witness
  for all four § 4 shapes; representation erasure has not flattened its
  application tree.
- The new backend has a green recursive control-flow stack-safety witness;
  finite tail `Continue` execution does not accumulate host wrappers or host
  frames at the causally established fixed depth, while same-ABI real
  conversion, ABI changes, and pending continuation work remain intact.

`/add-backend` invokes the audit, reads the matrix, and blocks on the new column unless every applicable cell is green. "The backend builds the corpus" is necessary but not sufficient — the audit additionally proves every shape *crosses at runtime*, which a build-only pass does not. The gate is what makes "a build-only / stubbed shape can never hide again" structural rather than a matter of remembering to check.

## How to report

Produce the **matrix** as the headline artifact: rows = shape axes (§ 1), columns = `(backend × direction)` (§ 2), each cell one of:

- `R{golden:protocol}` — runtime-exercised, naming the golden/protocol and annotating its argument/result leg, owner, origin and consuming assertion under § 2. Cite any justified shared-owner reuse.
- `I{spec-banner / docs-banner / spec§ / emit§}` — a genuine impossibility recorded as a concrete known caveat, naming both banners and cite sites with the discharge verdict. `I` is not green.
- `—` — not applicable (shape has no meaningful crossing in that direction; state why).
- **`RED`** — build-only / absent / stubbed with no carve-out. The finding.

Then group findings:

1. **Red cells — missing runtime coverage** — `(shape, backend, direction)`, why it's red (build-only / absent / stubbed), and the focused golden to write (or `run.args` protocol to add). Each is a missing-golden bug per AGENTS.md § Universal rules.
2. **Per-backend opt-outs** — runtime goldens whose `build { ... }` omits a backend other goldens cover (cross-ref `audit-corpus`).
3. **Caveated cells** — each `I` cell, its mirrored banners, and why the backend column is not fully green.
4. **False-impossibility carve-outs** — claimed-impossible cells whose discharge verdict is `fixable` against the escape-hatch standard (cross-ref `audit-spec-drift` § 7).
5. **Internal-vs-boundary conflations** — any HKT golden credited with boundary coverage it doesn't have (its host fns don't cross a dictionary), or a `(deferred)`-style comment manufacturing a false alarm about an internal-only carrier.
6. **Conversion-leg/owner gaps** — arguments credited as results, internal stages credited as host-callable stages, or unchanged echoes credited as concrete recovery/consumption. Identify the distinct applicable owner and missing witness without mechanically multiplying contexts.
7. **Polymorphic application-stage witness** — per backend, cite the running
   adjacent-direct-binder, singular returned/computed-application,
   adjacent-first-class-binder, and observable-order evidence plus the
   occurrence-appropriate emitted realization. Missing or flattened stages are
   findings even when the boundary matrix is green.
8. **Emission substitution** — any matrix cell credited to an emission case, or any claim that an independently usable facade closes a missing runtime crossing. Cite the supplemental emission evidence separately without changing the cell.
9. **Recursive stack-safety witness** — per backend, cite the deep finite
   structured-state GREEN result with its exact iteration count and expected
   result. Per semantically distinct adaptation owner or realization, cite the
   executing wrapper-growth RED, restored GREEN, and causal exact-carried-value
   no-wrapper guard; one shared-layer pair covers its consumers, while each
   backend-local owner requires its own pair. Cite same-ABI real-conversion,
   different-ABI, and genuine-pending-work controls. Proportional host-stack
   growth, a compile/setup-only RED, or missing evidence is a finding even when
   ordinary recursive cases pass.

For each finding, cite the shape's spec anchor (§ 1), the golden/protocol (or its absence), and the backend's family.

**Default: report only.** If invoked with a fix-it directive, follow [`ai/topics/audit-fix-mode.md`](../../topics/audit-fix-mode.md): for a red cell whose shape already has a runtime golden on other backends, add the missing backend to the golden's `build { ... }` block and run it; for an absent shape, write the focused roundtrip/exec golden. Do **not** autonomously land an emitter change to make a newly-written golden pass — that is backend-emitter work (`kio-rs/src/backends/`) gated by [`ai/topics/emit.md`](../../topics/emit.md); surface the emitter gap as the finding and let it be fixed deliberately.
