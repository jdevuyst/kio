---
name: add-backend
description: Add a new host-language backend end to end — semantic-capability and family classification, emitter, independent runner, genuine runtime/public-interface and recursive stack-safety coverage, distinct emission evidence when needed, devcontainer + CI — gated on completeness/spec-drift-§7/partial-impl-§6, binder hygiene, and adversarial review
allowed-tools: Read, Grep, Glob, Bash, Edit, Write, Skill, Agent
---

# Add a backend

A **backend** is the compiler-side unit serving one host language: an emitter
that lowers Kio's post-typecheck Kio' IR into idiomatic source for that
language, plus the contract a host calls against (`specs/backends/<lang>.md`),
the host-author guide (`docs/hosts/<lang>.md`), a test runner, and the corpus
coverage that proves every spec-admitted value shape crosses that host's FFI
boundary at runtime, plus independent backend-first evidence that an ordinary
host can consume the generated public facade. The current backend set is the set of
`specs/backends/*.md` files excluding `specs/backends/README.md`; do not
hardcode a backend count in this skill or in backend work. The existing
backends are the ground truth this skill is distilled from, but the process
below is **general**.

This skill is a **checklist-driven process**, not a tutorial. It references
the canonical homes for every contract rather than restating them — the
emitter framework map in [`ai/topics/emit.md`](../../topics/emit.md), the
cross-cutting FFI contract in
[`specs/backends/README.md`](../../../specs/backends/README.md), the
per-backend page structure in [`ai/topics/specs.md`](../../topics/specs.md) §
What goes into a backend spec, the runner protocol catalogue in
[`ci/infra/kio-test-runner-rs/README.md`](../../../ci/infra/kio-test-runner-rs/README.md),
and the framework convention in
[`kio-rs/src/backends/mod.rs`](../../../kio-rs/src/backends/mod.rs)'s module
docstring. Read those; do not duplicate them here.

**The acceptance contract is a single hard gate.** A backend is not done when
"the corpus builds." It is done when
[`audit-backend-completeness`](../audit-backend-completeness/SKILL.md)'s
`(shape × direction)` matrix for the new backend's column is **fully green** —
every applicable cell runtime-exercised by a golden, with no known caveat —
and its separate emission evidence and the rest of the backend audit set are clean,
followed by an adversarial review. § The completeness gate and § The
audit-set gate make this structural.

## Before the first emitter line: read the rules that bite

Backend work is governed by `AGENTS.md` § Universal rules and the audit
suite. Read these before touching an emitter — each one has a sweep that will
fail the change if violated:

- **Per-backend limitations: only the genuinely impossible, mutual-cited.**
  A new backend is presumed to implement all of Kio, carries no independent
  version or maturity tier, and starts with the required mirrored `Host API
  stability: evolving` field. That field concerns compatibility only and
  grants no caveat, completeness, correctness, or acceptance relief. Any known
  caveat is a hard pre-landing blocker: stop and surface it to the user; normal
  acceptance does not admit a caveated backend. A carve-out is admissible
  *only* when the host language fundamentally cannot express the spec — never
  as a way to defer fixable work. The standard is
  [`ai/topics/emit.md`](../../topics/emit.md) § The escape hatch: genuinely
  impossible only when the host has **no** escape hatch at all (no `unsafe`, no
  FFI, no unchecked cast — e.g. Elm).
  Everywhere else, "the safe path is hard" is not "impossible." If the user
  explicitly authorizes an exceptional caveated backend after the skill stops,
  the concrete caveat appears in matching top banners in
  `specs/backends/<lang>.md` and `docs/hosts/<lang>.md`, and the emitter code
  comment names the detailed spec section. That exceptional publication is
  outside normal `add-backend` acceptance.
- **Bugs surface; goldens demonstrate behavior, not workarounds.** When the
  new backend can't build / run a golden the spec admits, fix the emitter —
  do **not** omit `target=<lang>` from the golden's `build { ... }` block,
  do **not** add a `|| exit 0`-style guard, do **not** reshape the `.kio`
  source (extra annotations, monomorphisation, alias scaffolding) to dodge
  an emitter gap. Failing goldens stay in place.
  Goldens are cross-implementation language, diagnostic, and runtime tests:
  case-owned code never reads, copies, greps, patches, imports, or native-
  compiles generated host-backend files. It may pass an output directory
  opaquely to a fixed runner protocol. Kio' is the explicit exception because
  it is a specified backend-neutral phase artifact: a golden may read or
  assemble it when that artifact or dynamic-load boundary is the subject, and
  harness-owned phase checks remain valid.
- **No partial implementations.** A guard that narrows on a property of a
  spec-admitted shape and silently identity-passes the complement is a
  finding, not a limitation
  ([`audit-partial-implementations`](../audit-partial-implementations/SKILL.md)
  § 6).
- **Generated bindings are outside the user-reachable namespace.** This covers
  package/module helpers, locals and parameters, backend type parameters,
  generated aliases or nominal owners, and imports or import aliases. A
  private implementation binding reserves an unreachable identity class where
  host syntax or identifier mapping permits one; otherwise it allocates
  deterministically from the complete namespace-specific seed. A host-visible
  facade identity instead uses shared
  [historical public-name allocation](../../../specs/backends/README.md#public-name-allocation),
  preserving surviving entries while resolving new native collisions.
  Classify each import-introduced identity into
  the host value, type, module, package, or other namespace that actually
  resolves it; there is no presumed standalone import namespace. Keep actual
  namespaces separate unless the host merges them, and render every declaration
  and use from the same identity. A counter, hash, or conventional prefix alone
  is not a collision proof. The canonical rule is
  [`ai/topics/implementation.md`](../../topics/implementation.md) § Generated
  binding hygiene; [`audit-generated-binder-hygiene`](../audit-generated-binder-hygiene/SKILL.md)
  is a backend acceptance gate.
- **Design the uncommon spellings too.** For each [naming rule](../../topics/emit.md#source-names-and-interoperability)
  that changes a public name, show the declaration and a call or type
  annotation in the host, including a sibling competing for the escape.
  Test the exact owner of each spelling for simultaneous additions
  and both orders of introduction in sealed history.
  Explain why the native spelling or existing fallback suffices or where
  the host rules it out.

- **The public FFI is a human-facing API.** A backend is not acceptable merely
  because its generated facade is deterministic, collision-free, and accepted
  by the host compiler. A normal host author must be able to discover, name,
  construct, pass, and inspect boundary values with the language's ordinary
  tools and idioms, using the backend spec and host guide rather than reading
  generated internals. Preserve Kio package/module/declaration ownership in the
  host's natural namespace and type mechanisms; do not flatten unrelated
  nominal declarations into one global bucket, make opaque codec/hash names
  the normal public spelling, expose body-erasure carriers and casts through a
  statically typed facade, or document a helper that conceals an unusable real
  API. Read [`ai/topics/emit.md`](../../topics/emit.md) § Runtime model and
  discharge
  [`audit-backend-family-conformance`](../audit-backend-family-conformance/SKILL.md)
  § Human-usable host facade. Before implementation, write short complete
  proposed host examples and public declarations. Identify which native
  namespace owns each name and why a caller needs each qualifier. Then
  [compare native representations](../../topics/emit.md#compare-native-representations),
  covering ordinary
  capability setup, package creation, calls and data/callback operations in
  both directions. Use that audit's workflow/necessity record to explain the
  whole API and remaining ceremony. Run the planning check in
  [Package namespace](../../topics/emit.md#package-namespace) on those examples.
  Include argument construction, generic choices, callbacks and the first
  call that crosses any native limit on arity or representation. Explain
  the name of each generated type in terms of its purpose to the caller.
  At acceptance, reconcile the examples with the actual public declarations
  and independently authored host evidence.
  Test the proposed shared rules with the
  [Kio-to-Kio identity check](../../topics/emit.md#kio-to-kio-identity-check):
  target-specific calling, naming and representation machinery must not become
  unconditional requirements when Kio already expresses the same interface.
  Apply [Nominal values and structural host views](../../topics/emit.md#nominal-values-and-structural-host-views)
  before choosing carriers: compare standalone nominals, named row fields or
  cases, restricted members and host-selected bindings. Carry the comparison
  through generics, callbacks and opaque containers. A universal wrapper rule
  or universal payload-erasure rule is not a representation argument.
  Compare the proposed caller experience with the
  [evidence on host API ergonomics](../../../evidence/host-api-ergonomics.md), including
  a useful approach from a different backend family. Work through the
  [shared example portfolio](../../../specs/backends/README.md#host-interface-example-portfolio)
  with native host clients, adding focused examples for uncovered mechanisms.
  Include a downstream caller of a library that publishes an inferred
  result when the host supports it. Check private and public imports
  against what the language tools and runtime expose.
  Apply its [construction and inspection capability checks](../../topics/emit.md#preserve-construction-and-inspection-capabilities)
  to every public view and conversion; weaker nominal static checking never
  authorizes exposing a private projector or bypassing a private constructor.
  Apply emit's [Proportionate naming limits](../../topics/emit.md#proportionate-naming-limits)
  guidance before expanding machinery for extreme names.
- Before omitting or replacing a host operation, apply the [decision rule](../../topics/emit.md#new-assumptions-about-a-host).
  Identify the precedent or seek a decision. Include the independent client,
  controls for the affected checks and any applicable lifetime or effect
  test in acceptance.
- **A settled backend decision propagates to every semantic peer.** State one
  backend-neutral law and its applicability predicate, then record independent
  applicability, conformance, and evidence results for every shipping backend
  and relevant occurrence. The discovery language and its family do not define
  scope. Follow [`ai/topics/emit.md`](../../topics/emit.md) § Decision record
  and propagation gate; an originating emitter being green is not completion.
- **Place rules and code at the narrowest truthful shared level.** Universal
  and capability-cohort policy is shared, including when a cohort crosses
  family boundaries. A family abstraction is justified only after every member
  independently agrees. Keep host syntax and genuinely unique integration
  leaves in the backend, and apply the same classification when an audit or
  ergonomic improvement first exposes the rule.
  Before implementing a decision, locate its owner in the shared backend
  code. Reuse it wherever its inputs and meaning apply to the new target.
- **Surface forms must not survive into Kio'** — an emitter consumes strict
  Kio' already classified into `Expr::Low*` / `Expr::Enriched*` nodes; it
  never sees, and must never reintroduce, a surface-only form. (This is a
  property of the input, not something the new emitter can break, but know
  it so you don't re-derive call-site kinds the recovery passes already
  established.)
- **Checked-in files are written for outside readers.** No worktree paths,
  no session/box specs, no user identity in `specs/`, `docs/`, source,
  comments, commit messages, or CI config
  ([`ai/topics/no-leak.md`](../../topics/no-leak.md)).
- **Optimizations are justified, not assumed.** Any "for speed" complexity
  in the emitter or runner carries a recorded measurement or golden-pinned
  observable change (§ The runner names the standing example: no premature
  `-j`).
- **Performance is part of backend acceptance.** Before calling a backend
  complete, inspect planning and emission complexity, duplicated preparation
  across artifacts/targets, generated-source size and nesting, and real host
  compiler wall time and peak RSS on a natural wide package. Discharge
  [Generated-output proportionality](#generated-output-proportionality) and the
  [comparative runtime check](#comparative-runtime-check), not merely a speedup
  against the latest candidate. This is a focused acceptance
  gate, not an automatic broad benchmark or an invitation to add unmeasured
  optimization machinery.
- **Finite Kio recursion must not consume host stack per iteration.** Exercise
  a deep `rec(loop)` program whose recursive state carries a structured result
  and a continuation/function value through an elaborated branch. A tail
  `Continue` that reinserts the exact carried function value already in the
  destination slot representation, with no pending semantic conversion, must
  not add another host wrapper or stack frame. Require controls that retain a
  same-ABI edge with real conversion work, a different-ABI edge, and genuine
  pending continuation work. The fixed-depth runtime witness runs GREEN on
  every backend; record its exact program, iteration count, and expected
  result. For each semantically distinct adaptation owner or realization,
  observe that same input reaches execution and fails from wrapper/host-frame
  growth with the wrapper-growing behavior restored, then passes after
  restoring the fix. One shared-layer RED/restored-GREEN pair covers all
  consumers of that layer; each backend-local owner requires its own pair.
  Retain a causal guard at the layer owning the adaptation.

The trigger table also points at
[`ai/topics/emit.md`](../../topics/emit.md) (editing under
`kio-rs/src/backends/`), [`ai/topics/specs.md`](../../topics/specs.md)
(editing under `specs/`), [`ai/topics/docs.md`](../../topics/docs.md)
(editing under `docs/`), and
[`ai/topics/kio-authoring.md`](../../topics/kio-authoring.md) (editing a
`.kio` file — the goldens). Read each before you touch that area.

## Early reconnaissance — inspect comparable implementations

Before choosing an implementation approach, read the code of existing backends
with relevant host capabilities, not just similar syntax or the same family
label. Different peers may be useful for different concerns. Trace representative
paths through shared preparation, emission, the public facade, and the independent
runner; inspect the corresponding regression and emission tests.

Record a short reuse map covering the backend-relevant entries in the
[performance inventory](../../topics/implementation.md#compiler-performance-architecture)
and applicable shared API and architecture decisions. Follow
[Backend quality and implementation cost](../../topics/emit.md#backend-quality-and-implementation-cost):
identify shared owners and preconditions, required properties, optional-cost
trade-offs, existing evidence and guarding tests. Account for each relevant
entry through inheritance, independent realization, structural absence or a
concrete optional-cost decision; neither copying every optimization nor a new
experiment for every entry is required. Use Step 3 and the hard-won lessons as
navigation aids, not substitutes for inspecting callers. Existing code is
implementation evidence, not contract authority: verify applicability against
the target host's capabilities and the governing specs before reusing it.
This reconnaissance informs Step 1; it does not inherit a peer's classification
or justify copying its local implementation instead of using shared code.

### Generated-output proportionality

Generated output must remain practical in absolute size and in how it grows.
Compare a small package, a natural larger package, and a bounded scaling fixture.
Account separately for executable bodies, runtime support, public declarations,
and serialized metadata, including companion files. Compare like inputs and
output roles: a loaded program's size is not the size of its loader's source.
Challenge repeated bodies, complete inventories copied per call or boundary,
and unused analysis metadata. Sharing compiler planning code alone does not
prove that its emitted results are shared.

For an existing backend, compare with a known-good earlier representation as
well as the immediate baseline; for a new target, use comparable backends and
the target's native mechanisms. Explain legitimate host-specific overhead
rather than impose a universal byte ratio. Measure relevant compile/load cost
and execution separately. A local speedup or correct output does not excuse
unexplained inflation or pathological growth. Check applicable peers and use
shared fixes where the semantic requirements agree.

Pin each repaired duplication or scaling mechanism with a deterministic causal
guard at its owning layer: private counts/invariants in unit tests, durable
generated-artifact bounds in `ARTIFACT_SHAPE` emissions. Observe failure without
the repair. Keep timing measurements separate from ordinary test assertions.
If practical output requires a different representation, investigate that before
acceptance. An exotic target is not an automatic exemption: stop and present
the costs and alternatives, including not adding the backend, for a user decision.

### Lazy-target evaluation check

For a lazy host or emitted lazy representation, follow
[Strict evaluation on lazy targets](../../topics/emit.md#strict-evaluation-on-lazy-targets).
Trace body and facade demand, and obtain bounded pure-data retention evidence
alongside effect-order checks. An optimized-only pass or ordered IO alone does
not establish the required evaluation behavior.

For conditional and Boolean operations, apply
[Native Boolean and branch recovery](../../topics/emit.md#native-boolean-and-branch-recovery).
Trace the actual body representation before choosing native operators. Exercise
inline nested macro/operator branches with no avoidable thunk construction or
call, plus an opaque callback that remains conditional and an eager effectful
thunk factory. Where the host retains an exact custom Boolean carrier, verify
its extra payload survives the skipped branch. Record firing and compile/runtime
cost separately; a native operator spelling alone does not establish either.

### Generated call-depth check

Follow [Generated call depth](../../topics/emit.md#generated-call-depth) in
addition to the recursive witness: inspect straight-line bindings/sequences,
immediately invoked closures, adapters and elaborator-generated continuations.
Run a bounded sequential-work witness through the actual runner and distinguish
semantic nesting from avoidable emitter/interpreter frames. Preserve lexical
scope and effects; do not infer continuation cardinality from a library name,
rely on increased stack limits, or treat one passing depth as a general proof.
Reuse existing causal guards and shared owners where applicable.

### Comparative runtime check

Before acceptance, compare generated-program execution on a small, bounded set
of representative workloads with a few existing backends. Prefer a small
selection of existing castles for realistic feature combinations and established
runners/oracles, supplemented by focused cases where those castles miss a
representation risk. Cover internal computation and host/callback traffic;
do not rely solely on trivial arithmetic or host-library work, or automatically
run the entire castle corpus. Choose peers deliberately: a similarly compiled target
and a contrasting runtime can provide different useful reference points.

Use the same Kio source, inputs, completed work and result oracle. Record actual
compiler/runtime versions and optimization settings, and account for warm-up,
caches and contention using [local-performance.md](../../topics/local-performance.md).
Separate emission, native compilation, startup and execution; the runner's
cheap CI profile is not necessarily comparable to another target's optimized
profile. Include the ordinary supported execution path and distinguish any
optimized comparison. Repeat bounded measurements when needed to exclude noise.

Treat results as a plausibility check, not a universal language ranking or a
fixed ratio. A native target unexpectedly losing badly to an interpreted one,
or a large gap between comparable optimized native targets, warrants tracing
representation, allocation, copying, dispatch and host-boundary costs. An
explained language/runtime difference is not itself a defect; an unexplained
large gap blocks normal acceptance. If reasonable target-native mechanisms
cannot make the result practical, surface the costs and alternatives rather
than accepting it silently. Keep this focused evidence out of ordinary
wall-time test assertions; discovered mechanisms get deterministic regression
guards at their owning layer, not a new broad benchmark suite by default.

Apply [conversion placement and cost](../../topics/emit.md#conversion-placement-and-cost)
to direct calls, callbacks and concrete values recovered through generics or
opaque storage. Check both value directions and measure per-value work
separately from cached planning; internal wrappers need a semantic justification.
Use the common [shared-data contract](../../../specs/backends/README.md#10-shared-data-stays-unchanged),
not a backend-specific snapshot guarantee. Cover unchanged data retained through
callbacks/generics and legitimate state changes through opaque host capabilities;
do not turn the latter into permission to mutate a shared Kio tuple. Follow
[host-value responsibility](../../../specs/backends/README.md#11-host-values-satisfy-their-declared-types):
keep general validation out of ordinary output. Assess which host crossings
can bypass static checks, including erased declarations and calls through a
shared dynamic runtime. Record `runtime_checks` applicability with the target
options. The current scope is JS, TS through JS, and Python. Seek explicit
approval to extend it. For every backend that supports `runtime_checks host_boundary`, add a
[paired host case](../../../test-data/emissions/README.md#host_interface).
Run the same valid calls through the ordinary and checked artifacts. Assert
the results and call order independently and compare them. Exercise invalid
calls only against the checked build. Use the [crossing checklist](../../topics/emit.md#conversion-placement-and-cost)
and [checked-call contract](../../../specs/backends/README.md#checked-host-calls).
For other targets test rejection of the setting. Preserve required
conversions, authorized opaque-payload access and effectful host operations;
do not confuse these with eager validation of unused values.

## Step 1 — Classify host capabilities and the authorized family

Establish host capabilities before choosing a mechanism or treating a family
label as an explanation. Record three independent classifications; none may be
derived from another merely because existing backends often correlate them:

Use native expressiveness to simplify host-authored code: demonstrate ordinary
calls and generic callbacks using the host's own type and module mechanisms.
Do not expose a type encoding merely because it type-checks; justify remaining
host-side wrappers and ceremony by semantic requirements, not emitter ease.
Keep public naming disambiguators compact: a short stable hash suffix with
explicit collision handling is not a full serialized identity in hexadecimal.

When the host has an optional type system, include support for it by default
without forcing fully typed host authoring. Prioritize the host user's idioms
and development culture; backend implementation difficulty alone never
justifies weakening the interface or shifting complexity onto its users.
Apply [Optional static typing and runtime erasure](../../topics/emit.md#optional-static-typing-and-runtime-erasure):
compare ordinary and typed host-author examples, keep typing plumbing
automatic, and verify that the static skin does not reify generic arguments
in an otherwise erased dynamic runtime. Passing the checker alone does not
establish an acceptable user experience.

Apply [`ai/topics/emit.md`](../../topics/emit.md) § Stable host release and
capability floor before selecting a mechanism. This workflow is a backend
admission, so the stable-release gate and floor evidence are mandatory; apply
the same gate to an existing backend only when the user has explicitly
authorized that re-baseline. Do not let compatibility with an older release
degrade the public facade or generated-code shape that the selected stable
line can provide.

1. **Authorized language family** — the current membership and shared idioms
   stated by
   [`specs/backends/README.md`](../../../specs/backends/README.md) § Language
   families. This is contract authority for the label, not causal evidence for
   a body representation or public type relationship.
2. **Body and storage profile, per internal region** — identify which regions
   retain exact host types, which use a universal representation, and which
   require reconstruction. `ReconProfile` follows the actual region that
   consumes reconstruction; it does not follow family membership or a global
   HKT label. One backend may legitimately classify different body, storage,
   and facade regions differently.
3. **Public HKT and other type relationships, per occurrence** — for every
   semantically distinct boundary occurrence, determine the exact relationship
   the host type system can express and the complete workflow that proves it.
   Do not collapse these rows into one backend-wide binary strategy. Summarize
   a capability cohort or family only after every applicable occurrence and
   member independently agrees.

Independently of those classifications, preserve every semantic
binder/application boundary required by the current applicable contract. Check
direct, escaped, and computed occurrences against their own evidence. Never
infer flattening, hidden-call staging, or another realization from family,
body erasure, declaration provenance, or an ABI shortcut.

**Write down the classification before any code** in the decision record:
family, each body/storage region, and each public type-relationship occurrence,
with the canonical applicability, conformance, and evidence results. Cite the
shared and per-backend specs for current public behavior and the inspected
implementation for its realization. This skill does not establish a new
public carrier or adapter; an unresolved contract row requires user authority
rather than an inferred mechanism.

Record Host API stability independently of those semantic classifications. A
new backend's value is `evolving`; promotion is a separate explicitly approved
transition after the then-current documented host API exists. `Evolving` never
authorizes a compatibility break during admission.

The same record names the selected stable line, the concrete ecosystem-native
public floor, each gating capability and admitted runtime/toolchain class, and
every ordinary stable source pragma, manifest/edition declaration, or
language-mode setting the emitted artifact or host build carries to enable
those capabilities. It names the exact repository resolution (including any
explicitly pinned delegated sub-toolchain) and the official release/support
evidence used at selection time. It also records the exact-resolution corpus
run and the floor-toolchain or floor-mode compilation of both the emitted
artifact and complete host-fence set with those exact stable settings. Floor
freezing, later compatibility changes, and reason-driven toolchain updates
follow the canonical emit rule rather than being redefined here.

**Compare `target` options across all shipping backends.** Read the
[per-target keys](../../../specs/package.md#per-target-keys), each backend
spec and the [`BuildTarget` catalog](../../../kio-rs/src/build_target.rs).
Include nested settings and choices offered by just one language. Compare
the host tasks they serve even when the keys differ. Apply the
[target option guidance](../../topics/emit.md#target-options) to the new
host. In the decision record, explain which options it needs and why
the others do not apply. Resolve uncertain cases with the user before
committing to a public interface. Implement and document every applicable
option.

For language-driven compromises, follow
[`Revisiting host-language workarounds`](../../topics/emit.md#revisiting-host-language-workarounds):
verify current upstream capability, distinguish it from the selected baseline,
and record only evidence-backed conditions for reconsidering the design in
[`evidence/backend-decisions.md` § Host-language constraints and reconsideration](../../../evidence/backend-decisions.md#host-language-constraints-and-reconsideration).

Implement both [target output modes](../../topics/emit.md#target-output-modes)
in the shared catalog and the backend writer. Document the packaging files
and the host-owned build in the backend spec and guide. Add the target to
the output switch tests and exercise the external client in both layouts.
Include the public and private module boundary in the host build.

Choose a concrete generation baseline deliberately, independently of the exact
development compiler pin. Follow [baseline coverage](../../topics/ci-development.md#baseline-coverage)
for each new backend and each additional generation. Declare the ordinary
execution method, one latest environment per implementation and a floor
with a lower test environment for each generation. Add a ceiling and its
test environment only for a documented compatibility limit. Update both
bootstrap tables and check the catalog against a freshly built compiler.
Keep exact pins in native mise or delegated manifests. Cover detection of the native tools
and any companion commands in `ci/src/toolchain/local.rs` and its self-test. Distinguish a checker/compiler setting from the runtime
actually executing an artifact. Run freshly generated code on both endpoints and check that the same
host program passes after regeneration at the same baseline. The maintenance entry
point is [refresh-target-language-compatibility](../refresh-target-language-compatibility/SKILL.md).

If the host needs a **new family row**, that is a
[`specs/backends/README.md`](../../../specs/backends/README.md) edit (the
conformance audits read the table at run time, so adding a family is a
README edit, not an audit-code change). A per-backend page that departs from
its declared family's shared idioms carries an explicit mutual-cited
divergence in host realization while still implementing the full Kio contract.
A family divergence cannot excuse an unsupported or degraded feature or serve
as a per-backend limitation.

### Proofs for this host

Before writing the emitter, work through the
[backend proof obligations](../../topics/emit.md#backend-proof-obligations).
For each obligation identify the corresponding implementation and
evidence on this host, or explain why the operation is absent. Check
any proof added for this host against the existing emitters too.
Confirm that `kio debug baselines` lists the new backend. Extend the
projection and dispatch readers and check their observations against
the emitted files for each supported mode.
Identify what each shared theorem leaves to this target. Supply the required
proofs and evidence with the implementation, update the emitter map and
proof index, and run the affected proof checks. Include the partially
flattened sum in both the emitter and host checks. Demonstrate that the
runner detects a wrong handler even when the payload survives.
Pass a saved callback between live instances. Exercise each supported
ownership mode. For checked crossings, distinguish the order of result
checks through two operations and revisit a suspended instance.
A successful host build
does not establish that an erased implementation matches its declaration.

## Step 2 — The body model and the FFI skin

These are the two zones every emitter splits into
([`ai/topics/emit.md`](../../topics/emit.md) § Runtime model). Know the line
between them before writing either: the **internal body** is the computation
no host ever reads, calls into the middle of, or sees the types of. The
**FFI skin** is the host's public contract (host record, structural boundary
representations, exported signatures, the per-signature boundary wrappers).
Body erasure does not weaken that contract's static guarantees or excuse an
unidiomatic interface.

**The body** is built per the Step-1 strategy. The shared, backend-agnostic
prep already happened upstream — an emitter consumes `Module<Routed>`,
classified into `Expr::Low*` / `Expr::Enriched*` nodes by
`structural_recovery` → `route` → `capabilities`
([`ai/topics/emit.md`](../../topics/emit.md) § Where emission sits). Dispatch
over the pre-classified families; don't re-walk for shape.

`FnDef` / `FnExpr` canonical `Signature` groups are the sole abstraction
authority: each type binder is one nested `Forall`, each value group is one
product-domain `Function`, and group order is preserved. Routed elimination
comes only from direct-call `type_args` and nested `LowTypeApplication` nodes.
Never recover grouping from source declaration spelling, callee identity, an
ABI arity, or another producer-side side channel.

**The FFI skin** realizes the cross-cutting structural conventions in
[`specs/backends/README.md`](../../../specs/backends/README.md). These are
**language-level commitments**, uniform across backends — the per-backend page
*shows* how the host realizes each, it cannot weaken one:

- **The package facade** (§ The package facade) — package-owned symbols
  (package handle, factory, host type, nominal types, and runtime-support
  items) live beneath the per-package **namespace**. Package-independent,
  static-only structural declarations may share a support namespace under
  § Shared static type declarations; verify complete independent outputs,
  both package search orders, structural type identity, and nominal distinctions.
  Apply [Package namespace](../../topics/emit.md#package-namespace) to generated
  runtime/support naming.
  Do not add host-facing adapters merely to retain duplicate static definitions.
  Derive readable native defaults from `pkg` and add a field in `naming`
  only for a distinct native consumer. Demonstrate the dependency declaration,
  import, and first call for defaults and for one ordinary custom name. Apply
  the package-namespace guidance to determine whether a fixed role name in
  the owning scope serves the caller. Every path below the facade
  preserves exact source module components and their boundaries plus selector
  role (nested module, type, or value) until target-language rendering. Preserve
  those identities when native lookup merges their namespaces, and allocate
  their names through the shared historical collision rules. Surviving entries
  retain their names under declaration growth and retirement. Apply the host's
  escaping and name-equivalence rules while keeping the result reasonable for
  a human host author to navigate. Do not replace a usable typed facade with
  string-keyed lookup, untyped universal-value handles, or host-side casts
  merely for emitter convenience. Where exact static expression imposes
  disproportionate host-side ceremony, apply the host-usability and
  trust-boundary judgment in § Optional static typing and runtime erasure of
  [`ai/topics/emit.md`](../../topics/emit.md), retaining all authorized guarantees.
- **Host record / host-trait descriptor** (§ 8) — one item per `host fn`
  and one declaration-keyed descriptor entry per `host type`. A `host fn print`
  in module `a` and one in module `b` denote distinct entries. Render their
  keys in the host's natural lookup scopes. A flat spelling can use a readable
  leaf when available and disambiguate actual collisions using the shared
  allocation rules. Where the facade exposes host type bindings, those
  entries are separately addressable but their mapping is not injective:
  compatible entries may select the same concrete host type or type
  constructor. Do not invent a wrapper, brand, tag, defined type, `NewType`,
  or marker solely to preserve opaque Kio identity in the host
  representation. Keep `(module path, leaf)` separate through protocol,
  runner, and emitter code; never recover the declaring module by splitting a
  flattened method name. Adding a backend adds a *renderer* that consumes the
  shared `host_descriptor`; it does not add a module scan of its own.
- **Products and sums** (§ Structural FFI shape conventions, § The
  right-spine walk) — the semantic shape follows the source-level type's right
  spine. `A & (B & C)` has three slots, while `(A & B) & C` has two with a
  nested product in the first. Apply the same grouping to sum alternatives.
  Compare native representations for constructing, inspecting, matching, and
  passing these values through generic code.
- **Newtypes** (§ 3-step key fallback, § Higher-kinded types) — keyed by
  bare newtype name, then `<modulepath>.<F>`, then positional `_<n>`;
  nominal entries in unified type declarations key by their declared type name.
- **Roles → host types** (§ 8 Role-binding layer + the per-backend
  atomic-type table) — `host type X role(r);` admits the corresponding Kio
  syntax at `X`. Prefer host-selectable bindings; where the target supports a
  natural default, make it overridable. Use a fixed backend mapping only after
  comparing similar host languages and existing Kio backends and showing that
  a truthful, reasonably usable configurable surface is unavailable. Record
  the comparison and decision in the emitter's module documentation and the
  host-visible policy in the backend spec and host guide. A per-role default
  or fixed table is an explicit backend FFI policy, not a rule by which the
  Kio role semantically chooses or infers representation. The role never
  implies extra host functions or ambient runtime.
- **Function-type FFI canonicalization** (§ Function-type FFI
  canonicalization) — Kio's strict System F arrow right-folds multi-param
  signatures to `Function(Product(A, Product(B, C)), R)`. Semantic
  right-spine slots are not the native argument list: preserve the prepared
  source-parameter partitions, so two parameters and one product parameter
  remain distinct native interfaces despite equal normalized Kio types.
  Preserve the declaration-head cut, returned callable stages, and direct
  versus substituted Unit distinction. Use the existing paired layouts and
  evidence checklist in [`ai/topics/emit.md`](../../topics/emit.md)
  § Semantic slots and native parameter grouping; a host-specific arity-limit
  shell is a documented realization, not permission to change Kio typing.
- **Polymorphic-newtype payloads** (§ Polymorphic newtype payloads) — a
  `type { Monad[*F]: [A][B](F[A] & (A -> F[B])) -> F[B] }` payload is
  the unary chain `Forall(A, Forall(B, Function(…)))`. Preserve its semantic
  binder/application order and keep constructor/projector identities around
  the complete payload. Determine each internal and boundary realization from
  that occurrence's current contract and evidence, not from family or body
  representation. A backend that lacks the required polymorphic-payload
  behavior is non-conformant. Fix it; if the host genuinely cannot express it,
  stop and surface the caveat rather than accepting the backend.

## Step 3 — Plug into shared infrastructure; do not re-port

The reuse story is the whole point: a new backend re-ports **nothing** of the
IR walk, the upstream recovery passes, the boundary callable topology and
execution layouts, the 3-step key fallback, the right-spine decomposition, or
(for typed bodies) the body-type reconstruction walk. The framework convention is in
[`kio-rs/src/backends/mod.rs`](../../../kio-rs/src/backends/mod.rs)'s module
docstring (read it first — it defines `Profile`, `RuntimeSupport`, the
per-module `par_iter` fan-out, and the runtime-support convention). **There
is no backend trait** — registration is a convention + a dispatcher arm.

The plug-in points, in the order a new backend fills them:

1. **`kio-rs/src/backends/<lang>/mod.rs`** — the registration convention:
   `pub fn profile() -> Profile` (the declarative cost-model descriptor:
   `native_records` / `native_sums` / `native_match` / `field_access` / `gc`
   / `runtime_support`), the `lower_package(...)` entry point returning a
   `<Lang>Package` (filename→content map) or an `EmitError`, the
   `RUNTIME_SUPPORT_FILE_PATH` plus its canonical fixed-content const or
   namespace-binding content function (if `RuntimeSupport::EmbeddedFile`), and
   `pub mod emit;` (+ `skin`, `runtime`, …). Inspect `go/` and `haskell/` as
   contrasting current examples, including Haskell's native body renderer and
   shared `ReconProfile` implementation, but copy only the plug-in points
   justified by the new backend's independently classified regions.
2. **`kio-rs/src/backends/<lang>/emit.rs`** — the BODY: `lower_package`, a
   `BodyEmitter` (term lowering / expression emission), exact host-type binding
   and literal emission appropriate to the target, and the exported-surface
   walk. Construct the shared compiler's numeric values under
   [the literal-value discipline](../../topics/implementation.md#numeric-literal-values);
   demonstrate actual integer-boundary, float-rounding, subnormal and signed-zero
   behavior through the runner. Native constant syntax and intermediate numeric
   conversions must not change those values. Keep independently justified regions in
   dedicated files. Go separates `emit`, `facade` and `facade_skin`.
   Swift separates its runtime, skin and named-row realization. Haskell has
   separate reconstruction and skin modules. Rust separates rank-N rendering,
   row views and naming history from its main emitter. Organize those regions
   according to their responsibilities and the target's needs.
3. **The boundary facade / SKIN** — select the narrowest current planning and
   conversion architecture whose semantic predicate the new host satisfies;
   do not create a `<Lang>Shapes` registry merely because another backend has
   one.
   - Go is the prepared-facade example: collect
     `PreparedBoundaryCallableSites` once, realize semantic sites and
     site-local nominal dependencies in a language facade, and let only the
     live origin carry opaque execution capabilities into a bounded
     converter. Retained roots can contribute frozen declarations and stable
     aliases but never package execution authority; a backend's removal policy
     may render only a target-native, explicitly deprecated, genuinely optional
     compatibility declaration: structural omission where the host admits it,
     or an unconditional trapping default. It remains inert and follows live
     dominance as specified by [`ai/topics/emit.md`](../../topics/emit.md)
     § Retained host declarations. Generic product
     and sum declarations are keyed by prepared semantic identity rather than
     concrete payloads.
   - Swift prepares live-plus-retained facade declarations: build dispatch
     replays signature history and passes it to `lower_package_with_signature`,
     which collects `PreparedBoundaryCallableSites`. Realize its exact
     semantic shells and nominal relationships once in `PreparedSwiftShapes`,
     and thread each live site's paired execution layout through the bounded
     converters. Retained-only sites supply deprecated optional declarations,
     never execution authority. This preserves Swift's native public carriers
     while keeping its erased native body representation private; it does not license a
     backend-local shape registry or a second walk over raw public types.
   - The pure helpers in
     [`kio-rs/src/backends/skin.rs`](../../../kio-rs/src/backends/skin.rs),
     including the 3-step key driver and readable-name hash/claim schedule,
     are used only when the backend's specified naming rule calls for them.
     FNV-1a is the specified bounded fallback where the Rust or Java page
     calls for it; Swift uses the reversible prepared shell codec directly.
     Go's generic shell/site codecs and JS's direct keys do not hash concrete
     payload shapes.
4. **`kio-rs/src/backends/<lang>/runtime.rs`** — the runtime-support template
   or declarations, if the body needs named fragments. Go supplies an embedded
   support-file path plus a namespace-binding content function; Swift and Rust
   expose fixed embedded content; Haskell renders its private runtime
   declarations into the one-file facade. These fragments include Go/Swift's
   canonical `Unit` plus erased product/sum carrier adapters, Haskell's private
   strictness helper plus universal ADT, and Rust's `Rc<dyn Fn>` / `Rc<dyn
   Any>` ladder. Type-erased bodies often need little beyond those
   representation adapters.
5. **(regions requiring type reconstruction only) a `ReconProfile` impl** — in a dedicated
   `reconstruct.rs` (Haskell's is the ~130-line minimal template:
   `module_call_return_type` = `apply_subst(ret_ty, build_typearg_subst_from_sig(...))`,
   `accept_direct_enriched_slot` = `true`, `normalize_target_ty` = identity,
   `reconstruct_other` handles the one residual). The whole structural walk
   (`value_type_with_locals` in
   [`kio-rs/src/backends/reconstruct.rs`](../../../kio-rs/src/backends/reconstruct.rs))
   is inherited; you override only the divergence hooks. A region using a
   universal representation skips reconstruction; another region in the same
   backend may still require it.
6. **Wire it in** — declare `pub mod <lang>;` in
   [`kio-rs/src/backends/mod.rs`](../../../kio-rs/src/backends/mod.rs).
   Add a `<lang>_backend` function and a `dispatch_target` arm in
   [`kio-rs/src/cmd/build.rs`](../../../kio-rs/src/cmd/build.rs). Extend the
   shared `BuildTarget` field catalog for the options identified in Step 1.
   Validate and derive naming fields under
   [Package namespace](../../topics/emit.md#package-namespace)
   so their defaults work across every supported platform,
   and use the same effective native names in rendering, manifests, and
   output planning. Write the output files and runtime support if the profile
   declares one. **Honor the applicable per-module `par_iter` fan-out from
   day one:** drivers emitting per-module host source fan across modules and
   concatenate in deterministic `BTreeMap` order for byte-stable output.
   Whole-IR interpreter serializers such as Java/Python have no per-module
   host-source emission and are exempt under the framework convention.

**The generated-binding naming plan is a deliverable.** Inventory generated
values, backend type parameters, aliases and nominal owners, and identities
introduced by imports. For each family, identify every user-derived and fixed
helper identity that can share its host scope. For a private implementation
binding, choose an identity no legal Kio name can reach through the backend's
mapping, reserving an escaping/mangling class when the mapping can do so. If
neither host syntax nor a reserved mapping class is usable, record why and use
a deterministic supply seeded from the complete relevant host namespace:
value names for value bindings; type parameters, aliases, nominal owners, and
fixed runtime types for type bindings; and every authored, imported, or
generated identity visible where an import binds into that namespace,
including aliases and qualifiers when applicable. A public facade identity
instead uses the shared historical allocator with its exact semantic owner
and the host's actual collision scope. Do not conflate
host namespaces unless the host does. Compare names after the host's escaping,
raw-identifier decoding, normalization, truncation, and mangling rules. The
supply for a private implementation binding stays scoped to its lexical or
emitted owner so declarations outside that owner cannot perturb its spelling.
A colliding user binding added inside the owner may select a different private
spelling, but cannot change binding or program meaning. Public facade names
resolve actual collisions using the shared allocation-episode rules; surviving
entries retain their names as declarations are added or retired. Declaration and use rendering
consume the same identity; ad hoc per-template counters are not a substitute.
Any backend type substitution beneath `forall` alpha-freshens a colliding
binder and all bound uses before descent, including applied-head occurrences.
Property labels and structural-shape keys used only for lookup are not binding
families.

## Step 4 — The runner

Trace the [storage impact](../../topics/cleanup.md#registration), including delegated downloads and installed versions. Update the [machine record](../../topics/scratchpad.md#ci-machines) within the authorized scope.

The per-backend runner is what proves the emitted artifact actually runs and
crosses each shape at runtime. It constructs the host and invokes the package
**the way a real host would**
([`audit-runner-host-fidelity`](../audit-runner-host-fidelity/SKILL.md)
backstops this against `specs/backends/<lang>.md`). The protocol catalogue is
[`ci/infra/kio-test-runner-rs/README.md`](../../../ci/infra/kio-test-runner-rs/README.md);
read it for the exact named protocols and their structured host contracts.
Golden cases pass generated directories to this runner opaquely. Independent
host-source compilation belongs to `test-data/emissions/<lang>/`, not to a
golden or an adaptive runner; the two evidence paths are both required and
answer different questions.

The runner crate is a **single shared bin-only crate**
(`ci/infra/kio-test-runner-rs/`) — adding a backend adds a *binary*, not a
new subproject, so no new version mirror is needed. The deliverables:

1. **`Cargo.toml`** — a `<lang>` feature (`["dep:tempfile","dep:blake3","dep:fs2"]`
   for a native compiler) + a `[[bin]]` with `required-features = ["<lang>"]`.
2. **`src/bin/kio-test-runner-<lang>.rs`** — `fn main` (argv: protocol,
   ordered source-package names, target naming inputs and output directories
   per the [runner contract](../../../ci/infra/kio-test-runner-rs/README.md),
   `EXIT_USAGE = 2`,
   `EXIT_RUNTIME_FAILURE = 1` per `specs/exit-codes.md`) → a `<Lang>Runner`
   struct → `impl TestRunner` (the thin shared trait in
   [`src/shared/runner.rs`](../../../ci/infra/kio-test-runner-rs/src/shared/runner.rs):
   `host_api` infallibly projects the host API from the selected named protocol
   alone and deliberately receives no artifact path — the runner reads
   **nothing** from the package or emitted interface to discover signatures,
   shapes, host-type declarations, arities, roles, or fixture representations;
   conformance is the compiler's job — and
   `execute_artifact` synthesizes a `StubHost` driver + `main`, assembles the
   build tree in memory, resolves the binary through the cache adapter, spawns
   it, captures exit). A case selects a named protocol whole. It must not
   extend that protocol through per-case semantic arguments, sidecars, emitted
   comments, or ambient state. If two cases need different typed host
   inventories or fixture choices, define distinct named protocols or use a
   genuinely compile-only route.
3. **Artifact identity and the coexist protocol.** Follow the ordered
   artifact descriptors and independent name resolution in
   [Package namespace](../../topics/emit.md#package-namespace). Add naming
   inputs only for documented native lookup. The runner also implements
   `--protocol coexist`, the one two-artifact protocol
   ([`ci/infra/kio-test-runner-rs/README.md`](../../../ci/infra/kio-test-runner-rs/README.md)
   § The coexist protocol): one host program hosting **both** packages
   through their published factories with interleaved calls. Its repeated
   package-identity arguments preserve package order.
4. **Map the structured protocol exhaustively.** Each
   [`HostFnBinding`](../../../ci/infra/kio-test-runner-rs/src/shared/protocol.rs)
   carries exact qualified identity plus a structured `HostFnBodyKind`; each
   `HostTypeBinding` carries exact identity, arity, role, and fixture. Project
   those structures directly into the backend's host signatures and bodies.
   A module or leaf controls only the emitted member spelling — never infer
   semantics from a name, suffix, signature string, generated source, or a
   global leaf table. Typed-native adapters may translate a body through the
   shared
   [`CanonicalKind`](../../../ci/infra/kio-test-runner-rs/src/shared/canonical.rs)
   rendering vocabulary, but `CanonicalKind` is not a classifier. Handle every
   protocol body and fixture explicitly; an unimplemented or unknown body
   fails loudly (`panic` / `throw` / `fatalError` / `error`), never as a
   silent no-op.
5. **A name-mangling helper in
   [`src/shared/host_api.rs`](../../../ci/infra/kio-test-runner-rs/src/shared/host_api.rs)**
   (`<lang>_host_member`, feature-gated), plus any feature gates required by
   the shared runner modules the adapter actually uses.
6. **A one-level compile-cache adapter** under
   `src/<lang>/bin_cache/` — **mirror the `go` and `haskell` adapters**
   (`src/go/bin_cache/`, `src/haskell/bin_cache/`): a `<Lang>Cache` wrapper
   over `BuildCache`, a `<Lang>BuildTree` whose file set *both* defines the
   BLAKE3 cache key and is what `produce` writes (so keyed and compiled bytes
   coincide), a `BinArtifact` implementing **`CompilerAdapter`** (the
   one-level trait in
   [`src/shared/build_cache/mod.rs`](../../../ci/infra/kio-test-runner-rs/src/shared/build_cache/mod.rs):
   `request` → `ArtifactRequest`, `produce` → the single compile), a flat
   `CacheError`, and a `<compiler>_identity()` probe that **bakes the host
   platform into the cache subroot**.
   - **Enroll every actual native compile in shared compiler admission.**
     Inject the shared
     [`CompilerAdmission`](../../../ci/infra/kio-ci-scheduler-rs/src/compiler_admission.rs)
     capability into the cache adapter rather than reading scheduler
     environment from cache code. Acquire with `acquire_for` only at the
     actual compiler command boundary, after the per-key lock and second cache
     probe; warm hits and same-key waiters take no permit. Cache-disabled,
     direct, and coexist compiler routes acquire at the same boundary.
     `acquire_for` also propagates the held-resource marker so a compiler that
     launches another proxied compiler does not deadlock by reacquiring. Do
     not add a backend-specific gate.
   - **Thread the shared debug compiler observer through every compile route.**
     Parse `KIO_DEBUG_TEST_RUNNER_COMPILER_OBSERVER` with
     [`compiler_observer.rs`](../../../ci/infra/kio-test-runner-rs/src/shared/compiler_observer.rs)
     independently of `RunnerCacheConfig`, retain it outside the cache-mode
     branch, and use its command constructor for the regular, cache-disabled,
     direct, and coexist routes. Build the complete nested command before
     `CompilerAdmission::acquire_for`. Only actual compiles are observed:
     compiler identity/version probes, runtime launches, warm cache hits, and
     same-key waiters stay bare. Classify `KIO_TEST_RUNNER_COMPILER_WRAPPER`
     applicability by the actual compiler/wrapper protocol; unsupported
     invocations ignore that wrapper but still use the debug observer.
     Add a route-level argv test and keep `ci/infra/kio-test-runner-rs/src/shared/sccache.rs`'s readiness
     handling structural—exact configured-layer equality, never inference from
     the observer basename.
   - **Path-remap for cross-worktree reuse**: fold the compiler's path-remap
     flag into the key and the build (`-trimpath` for Go,
     `--remap-path-prefix` for Rust, `-file-prefix-map` for Swift). If the
     compiler has **no** remap flag (GHC), document the narrow residual: at
     the lowest opt level with no debug info the compiler embeds no build
     path and produces byte-identical binaries across worktrees, so reuse
     holds (mirror `src/haskell/bin_cache/mod.rs`'s comment).
   - **Check compiler-wrapper compatibility, not a rustc/non-rustc label.**
     The current Go/Java/GHC/Swift invocations do not use
     `KIO_TEST_RUNNER_COMPILER_WRAPPER`; supported C/C++/rustc-shaped compiler
     protocols may use sccache. Follow the actual compatibility and readiness
     rules in the runner README § Runner build cache and compiler wrappers.
     For an unsupported invocation, the content-addressed artifact cache
     remains the compile-skipping layer. Reuse the shared
     [`runner_cache_env.rs`](../../../ci/infra/kio-test-runner-rs/src/shared/runner_cache_env.rs)
     for the cache env vars.
   - **Pin the toolchain's default caches — no machine-shared leaks.**
     "Mirror the go/haskell adapters" is about the cache *structure*, not
     only what those adapters happen to redirect — so enumerate every
     cache/state location the new compiler writes *by default* (build
     caches, clang-style module caches, package-manager dirs) and pin each
     per-compile under the staging tempdir (`out_dir`) or into the cache
     root. A bare compile leaves them at a machine-shared default
     (`~/.cache/go-build`, `~/.cache/clang/ModuleCache`), which the
     runner-hygiene norm forbids (runner README § Runner build cache and
     compiler wrappers) — Go pins `GOCACHE`, Swift pins
     `-module-cache-path` for exactly this reason. Don't reason from
     "does the toolchain cache have a locking race?" — the norm is
     hygiene (keep machine-shared writes inside the cache root), not
     race-avoidance. Verify mechanically:
     [`ci/src/checks/cases/hermeticity.rs`](../../../ci/src/checks/cases/hermeticity.rs)
     runs a tiny golden per cache-backed target with `XDG_CACHE_HOME`
     redirected to a scratch dir and fails on any file written outside the
     runner's `kio/` cache root; add a `probe_target <target> <compiler>`
     line there for the new cache-backed target in the same change.
7. **Compile profiles — selectable, cheap by default; parallelism measured,
   not assumed.** The runner compiles at a `--profile`-selected optimization
   level (also settable for a whole run via `KIO_TEST_RUNNER_PROFILE`).
   The three profile names are backend-independent — deliberately *not*
   `opt-level=N`, since the numbers differ per compiler — and each runner
   maps its selection to the compiler's real flag, with **debug info off on
   all three**:

   | profile       | rustc            | ghc   | swiftc   | intent |
   | ------------- | ---------------- | ----- | -------- | ------ |
   | `unoptimized` | `-C opt-level=0` | `-O0` | `-Onone` | fastest compile |
   | `default`     | `-C opt-level=1` | `-O0` | `-Onone` | CI default — each backend's current cheap level |
   | `optimized`   | `-C opt-level=2` | `-O2` | `-O`     | slowest, most opt-sensitive |

   `default` preserves **each backend's current cheap level**. Rust's
   `opt-level=1` is near-free over `-O0` yet still runs the optimizer, and
   that mild opt has caught a real codegen bug `-O0` would have masked — so
   Rust's `default` sits one notch above `unoptimized`. Under ghc / swiftc,
   mild optimization (`-O1` / `-O`) costs real compile time, so `default`
   stays at the zero level (`-O0` / `-Onone`, coinciding with `unoptimized`)
   and `optimized` (`-O2` / `-O`) is the on-demand thorough pass. Go has no
   optimization levels, so the profile is a no-op there (the flag is still
   accepted and validated for parity). A new backend maps the three names to
   its compiler's flags and **folds the selected profile into its artifact
   cache key** (the profile name, or the real `-O` flag it maps to) so a
   `default`-built artifact is never served for an `optimized` request.

   **Do not add `-j` / `-num-threads` / codegen-unit parallelism without a
   measured win** — at the corpus's per-file scale the compile is dominated
   by compiler startup + frontend, not codegen, so in-compile parallelism has
   nothing to parallelize. The Swift and Rust runners both measured exactly
   this (a wash on each) and ship without it; the
   [runner-profile evidence](../../../evidence/ci-performance.md#runner-compile-profiles)
   records the Rust comparison — a standing instance of `AGENTS.md` § Universal rules —
   "Optimizations are justified, not assumed." The acceleration is the cache.
8. **Protocol host-body completeness gate.** Add a mechanical runner test
   (unit test or CI check) that enumerates every `RunnerProtocol` the new
   runner supports, expands that protocol's required host items, and proves
   the runner can construct a host body for every item. Do not rely on
   representative golden execution to discover this: a required host item may
   be declared by a package even when one happy-path run never calls it.
   Missing canonical / roundtrip / bespoke bodies are runner bugs, not
   optional coverage.

## Step 5 — The corpus upgrade (runner-first, emissions only when distinct)

The corpus upgrade starts with cross-implementation goldens that prove
language, diagnostic, runtime, and public-interface behavior through fixed
ordinary runner protocols. The runner's ordinary host compile/load/run is the
default public-interface oracle.

Add a backend-first `test-data/emissions/<lang>/<case>/` case only for a
backend-specific public-host fact that runner cannot naturally and
independently demonstrate, or for a durable generated-artifact fact. A
runner-duplicating emission is misplaced.

An emission never satisfies a runtime cell in
`audit-backend-completeness`.

For each applicable `target` option from Step 1, test each distinct behavior
and what happens on omission, including rejection for required settings.
Check the effect on the build, public artifact or running host. A test that
only parses the option misses an ignored setting.

For **most** shapes the existing `ffi_*` / `exec_*` goldens already list
every shipping backend in their `build { ... }` block. **Adding a backend
means adding `target <lang> { out
"out/<lang>/"; }` to those blocks and making the emitter pass** — not writing
new goldens. A shape with **no** existing runtime golden on any backend is a
corpus gap the new backend surfaces; write the focused golden (it benefits
every backend).

`test-data/goldens/00_success/ffi_two_packages_coexist/` is part of that
set: add the new backend's target to **both** of its packages' build blocks
(the runner-side coexist arm is the Step-4 deliverable). This is the
executable witness for
[`specs/backends/README.md`](../../../specs/backends/README.md) § The package
facade § Coexistence on the new column.

When a POC, castle, generated-package run, or other broad suite exposes a
backend bug, the fix must land with a focused golden too. Either wire an
existing focused golden so it runs on the new backend, or add a minimal
golden that reproduces the bug's shape directly. A POC/castle pass is useful
evidence, but it is not a substitute for a golden that prevents the same
backend regression from hiding in ordinary golden CI.

The backend's focused coverage also includes adversarial generated-binding
collision fixtures for every naming family it introduces in a value, type,
module, package, or other host namespace. Drive natural language/runtime paths
under nested legal Kio bindings through the fixed runner where the binding is
executable. Cover backend type parameters, generated alias/nominal owners, and
import-introduced identities at the host-compilation boundary. For an allocator, occupy its first candidate in
the same namespace in an emitter unit or mutation test; for a reserved
identity, pair the natural artifact fixture with a mapping/parser test proving
no legal Kio name can reach it under host equivalence. Exact private helper
spellings and other no-filesystem invariants stay in unit/mutation tests; do
not make a golden or emission implementation-shaped merely to force a private
collision.

Add at least one `HOST_INTERFACE` emission for the new backend. Its fixed
checked-in `host/`, independently authored from the public backend spec,
exercises semantic selector collisions: a value `child`, nested module `child`,
and public newtype `Child`, plus distinct module paths whose candidate host
renderings collide under the host language's identifier equivalence (for
example, a source underscore versus a path separator). Compile and navigate
the emitted artifact from that natural host code. The host must not be
generated, repaired, or extended by reading current output. Expected public
selectors may pin the documented ABI; private helper spellings may not.

Exercise the documented native integration path with a fixed consumer. From a
separate host project or process, make the generated package available using
the native dependency, install, or loading mechanism the host guide teaches,
import its public entry point, supply any host capabilities, create the
package, and invoke an export with an observable result. Use the same
`HOST_INTERFACE` case when it fits, or add a distinct case for the native
integration. Run `kio-ci test run emissions/<backend>/<case>` and record
the case path, native load/import and factory call, and result. The emissions
corpus lint checks the spec roster and the presence of a host case. Review
its source and exact execution to verify that it actually uses the public
integration path.

Also prove non-injective opaque host-type binding with evidence appropriate
to the facade. For configurable type entries, compile a host that binds two
compatible Kio `host type` declarations to the same concrete host type or
type constructor in the `HOST_INTERFACE` emission. Reuse a runtime protocol
when one naturally crosses both declarations, but do not invent a runtime
golden merely to prove that the host typechecker accepts equal bindings. For
fixed or erased mappings, use focused emitter unit/mutation evidence that two
declarations may share the documented
representation and that no nominal wrapper is synthesized. In every form,
separate declaration lookup remains intact.

Every emission is a direct child of the new backend bucket and has exactly one
empty `HOST_INTERFACE` or `ARTIFACT_SHAPE` marker; the filesystem is the
registry, so add no marker catalogue. Use `ARTIFACT_SHAPE` only when the backend
spec or a recorded optimization/resource measurement makes the exact path,
manifest, language mode, named public file, or portable artifact proxy durable.
Do not pin incidental formatting, helper names, or declaration order. Follow
[`test-data/emissions/README.md`](../../../test-data/emissions/README.md): one
root package and target matching the bucket, success-only `run.sh`, no
`run.args`/`oracles`/`KNOWN_FAILING`, immutable checked-in `workdir/`, and a
scratch copy below `$TMPDIR` for every build.

Before calling the corpus upgraded, run a **backend-wiring audit** over all
runtime packages, not just the standard `run.args` path:

- `test-data/goldens/**` cases with `run.args` **and** custom `run.sh`
  scripts; custom scripts often carry their own manifest under `workdir/`
  and can silently omit the new backend.
- `test-data/poc/*/workdir/*.pkg.kio`.
- `test-data/castles/*/workdir/*.pkg.kio`.

For each package that declares the runtime target set, the new backend must
be present. A genuine impossibility is a blocking caveat, not an opt-out. Then
run a selection audit that proves the orchestrator actually selected the new
backend for the cases meant to cover it. A matrix summary such as "`kio@<lang>`
passed N cases" is not sufficient unless the audited manifest set shows the
backend was listed in every in-scope runtime case, including custom-script
goldens.

Audit the emission bucket separately. Every target in the case must use
that backend. Run `kio-ci test run emissions/<backend>/<case>` while iterating
and `kio-ci test run emissions --impls=<backend> --all-cases` for acceptance.
A sampled run may miss the paired host case. Run it explicitly if needed.

The trap to avoid is **build-only / false coverage** — the
`run.sh` / `$KIO_TARGET` false-coverage trap. A golden that lists the backend
in `build { ... }` but is driven `construct-only` or `kio
check`-only proves the shape *compiles*; it does **not** prove the value
*crosses at runtime*. Coverage requires a protocol that runs the emitted
artifact (a `-main` tier, a testapi protocol, or a roundtrip) and actually
moves the shape across the boundary. § The completeness gate is what enforces
this — it is the audit that fires on a silently-absent or build-only cell.

A green `HOST_INTERFACE` or `ARTIFACT_SHAPE` case does not change that result:
emissions supplement the runtime matrix and never turn a build-only or absent
cell green.

When authoring or editing a golden, read
[`ai/topics/kio-authoring.md`](../../topics/kio-authoring.md) first (trigger:
editing a `.kio` file). Goldens demonstrate what a user would naturally write
— never reshape the source to dodge an emitter gap (§ Before the first
emitter line). Include the new backend in the applicable host checks.
Follow [local gate coverage](../../topics/local-ci.md#local-gate-coverage)
for each changed golden and for mechanical migrations.

When authoring an emission, read the same topic plus
[`test-data/emissions/README.md`](../../../test-data/emissions/README.md). Use a
backend-first exact selector; do not add its single backend target to every
other emission bucket.

## Step 6 — Spec, docs, devcontainer, CI

The non-emitter deliverables, each with a sweep:

- **`specs/backends/<lang>.md`** — the host-author contract, following the
  **9-section structure** ([`ai/topics/specs.md`](../../topics/specs.md) §
  What goes into a backend spec, swept by
  [`audit-backends-shape`](../audit-backends-shape/SKILL.md)): (1) a
  `Host API stability: evolving` field immediately below the title, an
  adjacent link to the shared Host API stability contract, plus a **family**
  declaration (`Family: <name>`), with no backend version, maturity tier,
  other stability label, or caveat banner, (2) concrete ecosystem-native
  public language floor, stable gating features, and any stable
  source/manifest language modes they require (not the exact repository
  toolchain resolution or a floating "latest" claim), (3) output layout, (4)
  loading protocol, (5) package API,
  (6) host record contract, (7) FFI surface (atomic / structural / carve-out
  categories), (8) item naming / mangling rule, (9) worked example.
  Every applicable universal or semantic-predicate shared property is
  **referenced** from
  [`specs/backends/README.md`](../../../specs/backends/README.md) by section
  number, never restated; the page records only the current host realization.
  Add the page to the § Backend pages list and the § Language families members
  column. Add the link to
  [`ai/topics/specs.md`](../../topics/specs.md)'s `specs/backends/` bullet.
- **`docs/hosts/<lang>.md`** — the narrative companion for a host author
  (trigger: [`ai/topics/docs.md`](../../topics/docs.md); the authoritative
  contract is the spec page, the guide may omit detail but must not
  contradict it). It carries the same `Host API stability: evolving` field
  immediately below the title, followed by an adjacent link to the shared
  contract, and no backend version, maturity tier, or other stability label.
  Normal acceptance has no caveat banner; if the user
  separately authorizes an exceptional caveated backend after the skill stops,
  its concrete top banner must match the spec page. **Altitude guard:** you
  just classified this backend's family and boundary machinery for the emitter
  — do *not* carry that framing into the guide. A host author embeds Kio in one language and cares about
  *what they see and do at the boundary*, not where the backend sits among
  Kio's families or how it contrasts with erased / native-HKT hosts; leave the
  taxonomy to a link and apply [`ai/topics/docs.md`](../../topics/docs.md)'s
  "why should a user care?" test to every sentence. Add the link to
  `docs/README.md` § Host integrations.
  The page's host-language fences are validated by
  [`ci/src/checks/docs/guides.rs`](../../../ci/src/checks/docs/guides.rs):
  its `kio` fences must assemble into one buildable example package (a
  `{file}` support set plus a file-backed-harness `main`, not `{ignore}`),
  and every host fence must receive its applicable validation: JS syntax plus
  the worked host example's actual facade execution; Python syntax plus
  Pyright for facade-importing fences; static host compilation against the
  facade or a documented self-contained illustration. Enroll the page in the
  script's explicit page/selector/dispatch routes and verify it was selected;
  an unrelated green run supplies no evidence for the new guide. Run the
  script before calling the page done and report these evidence levels
  separately rather than calling every fence a facade compilation.
- **Host API stability validation** — run
  [`repo-lint/backend-api-stability`](../../../ci/src/checks/repo/stability.rs).
  It derives the backend set from the spec pages, requires a matching guide and
  exact field on each, enforces the `evolving` introduction default and
  rename-as-remove/add semantics, rejects a field introduced after its backend
  pages outside the initial policy rollout, and checks the explicit transition
  record. Backend admission does not promote the field.
- **Backend list / count sync** — the canonical backend set is still
  `specs/backends/*.md` excluding the README. Keep the top-level `README.md`
  supported-host-language count in sync with that set and link it to both
  `docs/hosts/` and `specs/backends/`. The website derives its host-language
  list from the same backend set and `docs/README.md`; run
  `cd website && npm run prepare:docs && npm run audit` after adding the
  host guide. [`audit-website`](../audit-website/SKILL.md) is the
  mechanical backstop for this count/list sync.
- **Toolchain provisioning** — follow the shared ownership and mechanism policy
  in [local-tools.md](../../topics/local-tools.md#toolchain-provisioning-policy).
  Add direct compiler/runtime requests to native mise config/locks; bounded
  delegated-manager handlers pin both manager and child tool plus verified
  metadata/download identities. Do not copy versions into Dockerfiles/workflows
  or infer a child pin from its manager. Target installations and child stores
  use the [shared store](../../topics/local-tools.md). Extend
  `ci/src/toolchain/` and its command interface for language and environment
  selection, explicit native prerequisites, exact verification, and per-process
  execution. Prove side-by-side selection, reuse, and account-default/configuration
  preservation. Prefer maintained binary routes; source builds need an explicit
  reason and visible cost. Do not substitute the public floor for exact pins.
  The exact resolution runs the corpus; the minimum endpoint or a mode that
  truthfully enforces the floor compiles emitted artifacts and all host fences
  with the documented stable source pragmas, manifest/edition declarations and
  language settings. Include those settings and selected exact environment in
  native artifact cache identity. Container, CI and local commands consume the
  same selected execution owner, including delegated child paths and SDK state;
  account shims or agent profile edits are insufficient. If a runner fails
  *wholesale* — every case empty-output / exit 1 —
  check tool resolution as an early hypothesis, then inspect the first concrete
  stderr/setup/runtime cause before choosing a repair. That status alone does
  not distinguish a PATH gap from a runner defect. Never disable failing
  backend cases to hide the cause (`AGENTS.md` §
  Universal rules — "Bugs surface; never hide them").
- **`.devcontainer/Dockerfile`** — consume the shared provisioning owner and
  bootstrap pin. Add explicit system/SDK prerequisites where required; ordinary
  tool versions and delegated installation recipes stay with their shared owners.
- **CI** — register each generation and execution route in the
  [toolchain catalog](../../../ci/src/toolchain.rs). Add an independent
  [baseline host](../../../test-data/meta/baseline-witnesses.tsv) and
  verify its endpoints. Check discovery, provisioning, selection, the
  generated batch and host runner with the new backend. Verify that its
  emission bucket follows the same backend inventory without adding a
  separate marker registry. Local/direct emissions stay all-cases by default;
  the normal GitHub sampled lane selects one case for every available backend,
  not one global emission. Update the
  supported/portability set and selected environment for each admitted native
  route, with focused native installation/execution evidence. Other explicit
  native requests warn upfront that setup is best-effort; do not silently add
  them to supported bulk sets. A failed supported setup is a failure, never
  permission to reduce requested coverage to installed tools. Confirm
  the paired-jobs and bucket rules in
  [`ai/topics/repo-layout.md`](../../topics/repo-layout.md) when touching
  `ci/`. (The runner is one crate already in the version mirror; no
  `ci/src/checks/repo/manifests.rs` change is needed for a runner
  *binary*.)

## The completeness gate (hard acceptance)

**A backend is not done until
[`audit-backend-completeness`](../audit-backend-completeness/SKILL.md)'s matrix
for the new backend's column is FULLY GREEN.** This is the hard gate — run it
as the final acceptance step and treat any red or caveated-impossible (`I`)
cell in the new backend's column as a blocking failure, the same status as a
failing golden. The audit
already documents this contract in its § 6 How `/add-backend` gates on this
audit; honor it exactly.

Concretely, the definition-of-done is:

- **Every shape axis** (the audit's § 1: scalars/roles, product, sum,
  newtype, closure/function value in **both directions**, multi-group /
  curried closure, rank-N, existential, host-owned generic type, HKT
  carrier, functor/monad dictionary) has a **runtime-exercising** golden
  whose `build { ... }` lists the new backend and whose protocol crosses the
  shape in each applicable call kind and argument/result conversion leg
  (the audit's § 2), with distinct semantic owners discharged rather than
  merely an unchanged echo transported across the interface.
- **No build-only, no absent, no stubbed cell** in the new column.
  "The backend builds the corpus" is necessary but **not** sufficient — the
  audit additionally proves every shape *crosses at runtime*, which a
  build-only pass does not. This is what makes "a build-only / stubbed shape
  can never hide" structural rather than a matter of remembering to check.
- **Emission evidence is complete but separate.** The new backend has an
  independent `HOST_INTERFACE` case with exact native consumption evidence
  from Step 5, plus `ARTIFACT_SHAPE` cases only for durable spec/measurement
  facts. No emission is credited to a runtime cell.
- **The internal polymorphic application-stage witness is green** for the new
  backend: adjacent direct type arguments, a singular type application on a
  returned or computed value, adjacent type applications on one first-class
  value, and observable evaluation before a later application all run with
  their occurrence-appropriate realizations.
- **The recursive control-flow stack-safety witness is green** for the new
  backend: a deep finite `rec(loop)` carrying a product and function-valued
  state slot completes at the documented fixed depth. Its RED/GREEN evidence
  and causal guard distinguish exact carried-representation reuse with no
  pending work from same-ABI real conversion, different-ABI adaptation, and
  genuine pending continuation work.
- **Backend selection is complete.** The backend-wiring audit from § Step 5
  has no missing runtime manifests, including custom `run.sh` goldens whose
  manifests are not updated by the standard `run.args` bulk edit.
- **Any shape the host genuinely cannot express** is surfaced to the user as
  a blocking caveat. Even a correctly documented and discharged impossibility
  is not a green cell and cannot pass normal acceptance.

Run it scoped to the new column and block unless every applicable admitted
shape and conversion leg is covered. A missing HKT-boundary witness is a
coverage finding like any other admitted shape, not an acceptance exemption.

## The audit-set gate

The completeness gate is the headline, but a backend is accepted only when the
**full backend audit set** is clean, validated against the existing backends.
Run each and resolve its findings:

- [`audit-backend-completeness`](../audit-backend-completeness/SKILL.md) — the
  hard gate above; the only check that fires on a silently-absent shape.
- [`audit-spec-drift`](../audit-spec-drift/SKILL.md) **§ 7** — the
  per-backend carve-out **discharge**: it lists every claimed impossibility
  and forces the manual *genuine-vs-fixable* verdict against the escape-hatch
  standard. The only check that catches a **false** carve-out that passes
  every signal-based sweep. Also verifies spec-has / impl-doesn't and the
  degraded-support mutual-cite.
- [`audit-partial-implementations`](../audit-partial-implementations/SKILL.md)
  **§ 6** — silent-guard / catch-all fallthrough: a guard that narrows on a
  property of a spec-admitted shape and routes the constructible complement
  to an identity / pass-through arm, with no comment and no error.
- [`audit-generated-binder-hygiene`](../audit-generated-binder-hygiene/SKILL.md)
  — every private generated host/IR value, type, and import binding is outside
  its user-reachable namespace or uses a justified complete allocator, while
  every public facade identity uses the shared historical allocator, with
  alpha-renaming, declaration/use, nested-shadowing, and emitted-artifact
  collision evidence.
- [`audit-backend-family-conformance`](../audit-backend-family-conformance/SKILL.md)
  — the page declares its family and matches the family's shared idioms, or
  carries an explicit mutual-cited divergence in host realization while still
  implementing the full Kio contract. It also inspects representative emitted
  facades and real host call sites for human usability; a technically callable
  but opaque, flattened, cast-heavy, or non-idiomatic public API is a finding.
  It also audits cross-backend decisions against the semantic-applicability
  ledger; a family divergence cannot excuse an unsupported or degraded feature
  or an applicable peer left unassessed.
- [`audit-compiler-performance`](../audit-compiler-performance/SKILL.md) §§ 1,
  8–9, scoped to the backend and its shared consumers — account for relevant
  existing mechanisms, validate retained optional speed complexity, and
  discharge required scaling and execution evidence. This does not invoke an
  unrelated whole-compiler audit.
- [`audit-corpus`](../audit-corpus/SKILL.md) shared §§ 1–6 and Emissions 0–5 — the new
  backend is not quietly left out of the corpus (no per-backend opt-out
  lacking a mutual-cite, no deleted/bucket-bumped golden, no source reshape to
  dodge an inference gap, no absolute/checkout-local path), and its backend-
  first emissions obey the one-marker, independent-host/durable-artifact,
  scratch-build, and success-only contract.
- [`audit-backends-shape`](../audit-backends-shape/SKILL.md) — the spec page
  follows the 9-section structure and references the README rather than
  restating it.
- [`audit-runner-host-fidelity`](../audit-runner-host-fidelity/SKILL.md) —
  the runner constructs the host and invokes the package the way a real host
  would, compatible with the spec page — including independently deriving
  package-level names from harness-supplied package identity, never
  hardcoding them.
- [`audit-test-strategy`](../audit-test-strategy/SKILL.md) § Runner
  independence — the named protocol is the sole authority for signatures,
  shapes, exact typed-host declaration inventories, and fixture choices; the
  runner neither scrapes emitted artifacts nor accepts per-case semantic
  extensions that make emitter↔runner agreement tautological; golden-owned
  code never handles generated host files directly, while fixed-host emissions
  remain independent.
- [`audit-package-coexistence`](../audit-package-coexistence/SKILL.md) —
  the coexistence witness covers the new backend: `ffi_two_packages_coexist`
  declares it in both packages' build blocks and the runner's coexist arm
  genuinely hosts two live instances.
- [`audit-host-docs-snippets`](../audit-host-docs-snippets/SKILL.md) — the
  new host guide is covered by the snippet gate; every host-language fence
  validates, none demoted to dodge the check.
- [`audit-website`](../audit-website/SKILL.md) — the top-level README,
  `docs/README.md`, generated website language data, and landing page all
  agree on the derived host-language set and count.
- [`audit-no-leak`](../audit-no-leak/SKILL.md) — the new backend's files
  (spec, docs, source, CI, comments, commit messages) leak no
  session/machine/user context.

### The load-bearing trio

Three of these together make "a stubbed / opted-out / false-carve-out shape
can't hide" a **structural** property, not a matter of vigilance. State this
explicitly when reporting acceptance:

- **completeness** finds the **absent / build-only cell** — the shape that
  compiles, never crosses at runtime, and carries no comment, no error arm,
  no carve-out. None of the signal-based sweeps fire on it; this audit is the
  only one that does.
- **spec-drift § 7** discharges the **impossibility claim** — a *false*
  impossibility carve-out (a documented "Limitation" paragraph + an
  `EmitError` / `unreachable!` arm over a spec-admitted shape) passes every
  signal-based sweep; the manual per-carve-out discharge is the only thing
  that catches it.
- **partial-impl § 6** finds the **silent guard** — the catch-all
  identity-pass with no "unsupported" phrase, no error return, that none of
  the phrase greps catch.

Each closes a gap the other two leave open: an absent shape (no signal),
a false carve-out (signals present but the *claim* is wrong), a silent
guard (no signal, complement constructible). Drop any one and a whole class
of "looks done, isn't" hides. **All three must pass for the new column.**

## The adversarial review

Use the host-workflow review above while the plan can still change. Carry
its concrete counterexamples into implementation review alongside the
emitted artifact and host client evidence.

After the corpus is green and the audit set is clean, run an **adversarial
review** of the new backend — a fresh-eyes red-team pass that assumes the
backend is *not* done and tries to prove it, as the swift and haskell
pilots did. Spawn a subagent (or take the
adversary role explicitly) and hunt for:

- **A shape that compiles but is never run** on the new backend — pick each
  audit § 1 shape and trace it to a *runtime* golden + protocol that crosses
  it on this backend; a `build { ... }` listing without a crossing protocol is
  the false-coverage trap.
- **A native integration step supplied by the harness** — follow the
  documented host path from an independent consumer and check that native
  resolution, the import, package creation, and an export call are exercised
  in the exact Step 5 run. A host build that bypasses a documented package
  descriptor or loading step leaves that step unverified.
- **A guard that narrows and identity-passes the complement** — for each
  `convert_*` hook and body arm, name the constructible shape it routes to
  the catch-all and find the golden that distinguishes a correct emission
  from an identity pass.
- **A carve-out whose impossibility is false** — for each "Limitation" both
  sides, re-discharge against the escape hatch: is the safe / idiomatic path
  genuinely exhausted, or merely not attempted?
- **A reshaped golden** — a `.kio` source carrying an extra annotation, a
  monomorphised newtype, or alias scaffolding that exists only to dodge this
  backend's gap.
- **A forgeable generated binding** — for an allocator, choose the emitter's
  first candidate as a legal user binding in the same actual host namespace;
  for an import-introduced identity, classify that namespace as value, type,
  module, package, or another namespace according to host resolution. For a
  reserved identity, challenge the grammar/mapping proof with the nearest
  legal spellings and the host's decoding/normalization rules.
  Test item-level and local values, backend type parameters, generated
  alias/nominal owners, and import-introduced identities; nest shadowing
  bindings and verify declarations and uses still resolve to their intended
  identities after compilation. Do not treat a non-binding property/shape key
  as evidence for a binding family.
- **A family divergence with no mutual-cite or one that weakens the full Kio
  contract**, a leaked path / identity in a checked-in file, a runner host body
  that diverges from how a real host would call.
- **A facade identity flattened before rendering** — exercise a value `child`,
  nested module `child`, and public newtype `Child`, plus other distinct
  selectors whose candidate host renderings collide under the host language's
  identifier equivalence, such as source underscores with module separators;
  then add an unrelated declaration and confirm every pre-existing public
  selector is byte-stable. Reject declaration-order suffixes and APIs a human
  host author cannot reasonably navigate. Challenge the whole workflow and
  native alternatives in the family audit's § Human-usable host facade record,
  not only collision freedom or successful native compilation.
- **An injective opaque-host mapping disguised as type safety** — on a
  configurable facade, bind two compatible exact declarations to the same
  concrete host type or type constructor. On a fixed or erased facade, trace
  two declarations through the documented mapping without inventing
  configurable slots. Any generated wrapper, brand, tag, defined type,
  `NewType`, or marker whose only purpose is to keep their host
  representations distinct is a finding; separate declaration lookup must
  remain intact.
- **Generated-output inflation hidden by correctness or a local speedup** —
  challenge the size accounting, scaling evidence, historical or comparable
  baseline, and causal guards required by Generated-output proportionality.
- **Unexpectedly expensive generated execution** — challenge the workload and
  peer selection, comparability and explanations in the comparative runtime
  check; correct output and a faster latest candidate do not settle the gap.

Treat anything the adversary finds as a blocking finding: fix the emitter /
runner / corpus (never hide the shape), then re-run the completeness gate and
the trio. Report what the adversary probed and what it found.

## Hard-won lessons (concrete pitfalls from the pilots)

Bake these in — each is a real bug a shipped pilot hit:

- **Per-module name resolution, not bare-leaf.** Resolve host items and
  shape keys per **declaring module**, never by flattening to the leaf name or
  by encoding `(module, leaf)` into one string that later code must split —
  the boundary is module-qualified (§ 8 Namespace preservation). The Haskell
  pilot's **newtype-collision bug** came from leaf-name flattening: two
  modules' same-named newtypes collided. Two `host fn print`s in different
  modules are distinct entries; a naive-flat rendering that collides is
  forbidden.
- **Nested products do not determine native callable arity.** Apply the shared
  semantic walk without discarding source-parameter partitions. Check the
  public callable type and both adapter directions for callbacks as well as
  declaration boundaries; an internally flattened product must still cross
  as one native argument when it is one written parameter. Follow
  [`ai/topics/emit.md`](../../topics/emit.md) § Semantic slots and native
  parameter grouping.
- **Genuine runtime coverage, not build-only** — the `run.sh` / `$KIO_TARGET`
  false-coverage trap. A golden that builds for the backend but is driven
  construct-only or `kio check`-only never runs the artifact; the shape is
  *undetected, not unsupported*. Coverage means a protocol that runs the
  emitted artifact and moves the shape across the boundary (§ The
  completeness gate).
- **Emission evidence is not runtime coverage.** A fixed host that compiles or
  loads the public artifact and an artifact-shape check answer important
  backend-specific questions, but neither closes a language/runtime matrix
  cell. Keep those cases backend-first under `test-data/emissions/<lang>/` and
  keep golden-owned code away from generated host files. The specified Kio'
  phase-artifact exception does not extend to backend output.
- **Custom `run.sh` manifests are easy to miss.** A custom-script golden may
  assemble a temporary package from a private `workdir/*.pkg.kio`; updating
  only the standard `run.args` packages leaves that golden unselected for the
  new backend while the matrix still reports a clean run over the cases it
  did select. The backend-wiring audit exists specifically to catch this.
- **Runner protocol surfaces must be complete even for uncalled capabilities.**
  A package can require a host item because it is part of the protocol surface
  even when a particular execution path never calls it. The runner must
  synthesize a loud body for every required item so host construction itself
  is faithful.
- **Declaration heads and returned callables are different cuts.** The
  specified export facade may compact declaration-head groups; it must not
  absorb a returned callable's application stage or move effects across it.
  Cover closure and module-function values in both directions under their
  applicable public contracts, rather than deriving one arity from the full
  normalized arrow chain.
- **Representation is not application-boundary authority.** A representation
  is wrong when it loses semantic `Forall` / `Function` order required by the
  current applicable contract.
  Prove four distinct shapes on the actual runtime: adjacent direct type
  applications; a singular type application on a returned or computed value;
  two adjacent binder applications on one first-class polymorphic value even
  when both are work-free; and observable work before a later application.
  Establish the realization separately for each occurrence; never infer it
  from family or body storage. Constructor/projector identities wrap the whole
  payload rather than flattening its semantic application boundaries.
- **The false-carve-out worked example (why § 7 is non-negotiable).** The
  Haskell pilot's **functor-dict-at-boundary** was initially claimed
  *impossible* — a host fn whose parameter/return is a functor/monad
  dictionary. It read as a documented limitation with a matching emitter arm,
  so it **passed every signal-based sweep**:
  `audit-partial-implementations` § 6 excludes `unreachable!` / `Err` arms,
  `audit-corpus` saw no deleted golden, the mutual-cite was intact.
  Only the **`audit-spec-drift` § 7 escape-hatch discharge** caught it: the
  dictionary is an ordinary `fn`-parameter value (Kio has no typeclasses), so
  it falls to the uniform-`m` floor like any other residual — exactly as
  every other shape that isn't a typed host shape does. It was **fixable, not
  impossible**, and the carve-out was false. This is the cautionary tale: a
  plausible-looking impossibility is exactly what the signal sweeps cannot
  refute, and the § 7 discharge is the only thing standing between a false
  carve-out and a green build. **Never skip it.**

## Acceptance and reporting

The backend is accepted only when **all** of the following hold:

1. The emitter, runner, spec page, host guide, backend-first emission bucket,
   devcontainer toolchain, and CI enumerations all land together (`AGENTS.md` § Universal rules — "Language
   changes move the whole surface together").
2. The corpus carries genuine **runtime** coverage for the new backend — every
   shape axis crosses at runtime, no build-only or absent cell, and the
   backend-wiring audit shows the new backend is listed in every in-scope
   runtime package (standard and custom-script cases).
3. **The completeness gate is fully green** for the new column, and **the
   load-bearing trio** (completeness + spec-drift § 7 + partial-impl § 6) all
   pass — plus the rest of the audit-set gate.
4. The generated-binding naming plan, adversarial collision fixtures, and
   `audit-generated-binder-hygiene` result are clean; the human-usable-facade
   audit has an explicit acceptable host-workflow verdict, with representative
   public declaration excerpts and independently authored host call sites,
   separate from their compilation/runtime results. Reconcile the proposed
   host examples and native alternatives against the actual API using that
   audit's existing record. Include the
   [delivered interface review](../../topics/emit.md#review-the-delivered-interface)
   and identify which inventory examples still apply and which changed.
   Account for every rule that produces public names, including exposed
   helpers and names visible only in signatures.
   A missing rule or an avoidable encoding blocks acceptance. Any
   `ARTIFACT_SHAPE` case pins only a durable
   spec- or recorded-measurement-backed fact, and emissions were not counted as
   runtime cells. For long generated identifiers or filenames, distinguish
   generator amplification on ordinary input from extreme supplied names under
   emit's Proportionate naming limits. Use native artifact evidence for actual
   limits and reuse the existing bounded-mint mechanism where applicable;
   neither impose one host's limit on every backend nor infer an unlimited-name
   contract from a stress probe.
5. The runner's protocol host-body completeness gate passes.
6. Every native compiler route uses shared `CompilerAdmission` at the actual
   command boundary; cache hits and same-key waiters consume no permit.
7. The **adversarial review** ran and its findings are fixed (never hidden).
   Its opaque-host probe uses the facade-appropriate evidence from Step 5; it
   does not require a new runtime protocol solely for type-binding
   admissibility.
8. No known caveat remains. A genuine impossibility has been surfaced to the
   user and the normal acceptance workflow has stopped before landing.
9. The coexistence golden is green on the new column
   (`ffi_two_packages_coexist` runs the backend's coexist arm), and
   `kio-ci test run host-docs-snippets` passes with the new
   host guide selected and its applicable syntax, facade type-use/compilation
   and worked-example runtime checks evidenced separately.
10. Sealed signature-history behavior has paired source evidence: an old host
    still compiles wherever the backend claims source stability; a new host
    supplies and selects live items only; every emitted retained-only
    declaration is visibly deprecated; a live-plus-history declaration
    remains live; and no retained item enters loader/runtime/package dispatch.
    If the host cannot express an optional deprecated shim, or incompatible
    frozen epochs cannot share one exact declaration identity, the backend
    omits the affected root and closure and publishes the concrete
    source-compatibility caveat instead.
11. The release decision uses only capabilities in the maintained GA/final
    stable surface, available through stable defaults or the ordinary stable
    source pragmas, manifest/edition declarations, and language modes named by
    the floor, across every runtime/toolchain class the backend admits. No
    preview or unstable experiment carries the contract; the concrete public
    floor compiles the emitted artifact and complete host-fence set with those
    exact stable settings, the exact repository resolution runs the backend
    corpus, and neither is represented as an ambient moving "latest" target.
12. The backend performance review is clean: preparation and emission do not
    repeat per artifact or selected target without necessity; representative
    narrow and natural-wide packages discharge Generated-output proportionality;
    the comparative runtime check has no unexplained large gap; and the real
    host compiler has recorded focused wall/RSS evidence. Any
    performance-only realization has a causal firing/no-op guard and measured
    benefit, while a rejected optimization leaves no production complexity.
    Deep finite `rec(loop)` execution also passes the causally established
    fixed-depth host-stack witness on the backend, including structured state
    with a carried function slot. The reuse map accounts for relevant existing
    mechanisms and shared API/architecture decisions, with no unresolved
    required property or evidence. Optional-cost decisions follow the owning
    guidance and do not waive semantic or public-API acceptance.
13. The backend spec and host guide carry matching `Host API stability:
    evolving` fields, and the backend API stability repo lint passes. The
    compatibility status supplies no credit toward any preceding acceptance
    item.

If a slice is genuinely incremental, say so and leave the tracker open
(`AGENTS.md` § Universal rules — "No partial implementations") — do not call
the backend done with a red or caveated cell papered over. If a shape can't run
on the new backend, the case stays as a failing golden (the bug surfaces, it is
not hidden) and the backend does not land through this skill. If the host can
express the shape, fix the emitter; if it genuinely cannot, stop and surface
the caveat to the user.

In the release handoff, identify the new target’s entry in the
[host-language backend checklist](https://github.com/jdevuyst/kio/issues/4).
Its checkbox means that users can obtain a release containing the backend.
Leave it unchecked while implementing, accepting and merging the backend.
The [release skill](../publish-release/SKILL.md#publish-and-verify) owns the
update after publication.

Report: the release decision (stable line, ecosystem-native public floor,
gating features and stable source/manifest language modes, exact repository
resolution including delegated sub-toolchains, and floor/resolution evidence),
the classification (authorized family + body/storage regions + public
type-relationship occurrences), the semantic applicability ledger and shared
destinations, the per-backend deliverables landed, the shared-infra plug-in
points used, the completeness matrix for the new column, the backend-wiring
audit result, the backend-first emission cases and their markers/contracts, the generated-binding naming plan and collision fixtures, the
runner host-body completeness result, the human-facing facade evidence, the
audit-set results with the trio called out, the backend performance review and
focused source-size/host-compiler wall/RSS evidence, and the adversarial
review's probes and findings.

**Default: report only is not an option for this skill — it lands a backend.**
But when invoked against an audit with a fix directive on findings, follow
[`ai/topics/audit-fix-mode.md`](../../topics/audit-fix-mode.md) for the
commit discipline (logical commits, test before each, don't sign off or
push).
