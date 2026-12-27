---
name: audit-backend-family-conformance
description: Verify family declarations, semantic decision propagation, and a human-usable public FFI across every applicable backend occurrence
allowed-tools: Read, Grep, Glob, Bash
---

# Backend family conformance audit

`specs/backends/README.md` § Language families groups backends into families (`dynamic`, `erased-static`, `native-HKT`, …) by the constraints their host language imposes on emission. The table is the current contract authority for membership and shared idioms; membership is not evidence that a semantic capability or mechanism applies. This skill verifies each backend independently before grouping results, checks semantic decisions propagate to every applicable peer, and checks that the actual public FFI remains idiomatic and usable.

Read AGENTS.md § Universal rules — Backend decisions propagate by semantic
applicability, [`ai/topics/emit.md`](../../topics/emit.md) §§ Stable host release
and capability floor; Decision record and propagation gate, and
[`specs/backends/README.md`](../../../specs/backends/README.md) § Language
families before starting. The README is the source of truth for the family
list, member backends, and family-required shared idioms; this skill does not
hardcode them.

For optional optimization choices, pair this audit with
[`audit-compiler-performance`](../audit-compiler-performance/SKILL.md) §§ 8–9
under [`emit.md` § Backend quality and implementation cost](../../topics/emit.md#backend-quality-and-implementation-cost).
Keep semantic conformance distinct from adoption of a speed technique; compare
shared owners and actual consumers rather than requiring identical mechanisms.

For lazy hosts or emitted lazy representations, include body and facade demand
under [Strict evaluation on lazy targets](../../topics/emit.md#strict-evaluation-on-lazy-targets).
Do not infer pure-evaluation conformance from ordered effects or a family label;
keep lawful optimization and unintended retention distinct.

Before § 1, independently [review the delivered interface](../../topics/emit.md#review-the-delivered-interface).
For each backend, start with a task and a dependency before reading
the example client or emitter. What in the installed package leads to the first call? Check the
visible layout and the host's normal public documentation. Find the receiver,
signature and author's documentation without enabling private symbols.
Try a likely first mistake, such as supplying an argument of the wrong
type. Can someone recover in their own code?

Inspect Kio's own explanations in the host's help for the imported package.
Can readers tell which operations they supply and which they call, even
when both have the same name? Try a package with no authored comments and
one with partial documentation. Vary the host requirements and verify the
advice still holds.

## 1. Family declaration

For each `specs/backends/*.md` other than `README.md`, check:

- The page's family declaration uses the form `Family: name` where `name` is one of the family identifiers in the README's table. It is independent of any concrete-caveat banner.
- The family name appears in `specs/backends/README.md` § Language families.
- The family declaration in the page matches the family that the README's Language families table assigns to that page.

A page without a family declaration, or with a family that doesn't exist in the README, is a finding. A page whose declared family differs from the README's table is a finding (either side could be the canonical one — surface both for the user to reconcile).

Keep Host API stability separate from family classification. It is a
per-backend compatibility status, not a family trait, and neither family
membership nor a shared emitter/runtime implies equal values. Field mechanics
belong to [`audit-backends-shape`](../audit-backends-shape/SKILL.md). When a
change reaches a shared artifact, enumerate each exposed backend's value: every
`stable` row must remain compatible or use a compatibility-preserving split,
while an `evolving` row still needs explicit approval for a concrete break.

## 2. Shared-idiom conformance

For each family, the README's Language families section describes the family's defining traits (type erasure / generics shape / dispatch mechanism / ownership model / etc.). Establish each member's capability and realization from its own spec, emitter, emitted artifact, and runtime evidence before using a family summary. For each per-backend page in that family, check the page either:

- **Conforms** — its FFI surface, host record contract, item naming, and runtime-support choices realize the family's defining traits.
- **Diverges with mutual citation** — the page explicitly documents a divergence in how the host realizes the family idiom, the code emit site cross-references that spec divergence, and the backend still implements the full Kio contract.

A page that diverges without the mutual-cite is a finding. A divergence that rejects, omits, or degrades a spec-admitted Kio feature is also a finding: it is a per-backend caveat, not a family divergence, and mutual citation cannot turn it into a family-level escape hatch.

A page that adopts an idiom outside the family contract (e.g., a `dynamic` backend that mints host-language type names for structural shapes — something `dynamic` family contract says you don't need) is a finding *if and only if* the README's family description doesn't admit it. Some idioms are permissive ("`dynamic` family may mint types if its host has them; the contract is they don't have to").

## 3. Human-usable host facade

Apply the source-name/context-name and conversion-helper guidance in
[`emit.md` § Runtime model](../../topics/emit.md#runtime-model--the-body-and-the-ffi-skin), including its
distinction between public views and shared semantic representation.

For every backend, inspect representative **actual emitted artifacts and host
call sites**, not just the backend page. The public FFI is a human-authored API:
a host author must be able to discover, name, construct, pass, and inspect its
values through ordinary host-language tools and idioms, using
`specs/backends/<lang>.md` and `docs/hosts/<lang>.md` rather than reverse-
engineering generated source.

Start from the public interface a host developer can see, including
completion lists, generated documentation and types shown by the checker.
Group entries by the rule that produces them. Reconcile those groups with
the emitter, including paths for keywords, collisions, long names,
compatibility entries and generated helpers absent from the first example.
Check each group even if the guide never mentions it. For every group
that can escape into a sibling's spelling, check [which declaration
receives each name](../audit-generated-binder-hygiene/SKILL.md).
Two paths that call the same allocator can construct different requests. Record the native
owner, the name a caller would choose, the actual spelling and a verdict.
For each extra qualifier, prefix or suffix, demonstrate what ambiguity or
native restriction requires it. Try moving the operation to its natural
owner before accepting a flattened name. Confirm the same short name
can be used under two independent owners when the host permits it.
Follow aliases through type expansion to tell a private implementation
name from one a caller must read, write or find in completion.
If the host can instantiate a shared generic type directly, do so with
independent payload types. Exercise it through two unrelated functions
and through an alias with no function. Where support depends on which
shapes occur, compare an alias for the shape with an alias that uses it
inside a type argument. Isolate each occurrence so an unrelated use
cannot provide the missing operation or mask a deprecation error.
Check both orders of a collision
with a source name. Verify that distinct shapes with the same preferred
spelling remain distinct and an earlier sealed name stays with its owner.
For each rule inspect an actual declaration and the shortest call,
implementation or explicit annotation that would use it. Include generated
aliases, providers and nested owners. Check the first proposed spelling
against the [naming guidance](../../topics/emit.md#source-names-and-interoperability).
If a rule substitutes a generic prefix or a serialized identity, try
the established native disambiguation rule and report the specific
constraint, if any, that prevents it. Treat an avoidable encoding as a
finding even when the spec and a passing client both require it.

Inspect the complete caller emitted by a test driver. At each limit that
changes the calling convention, compare the last ordinary call with the
first adapted call. Construct its arguments from scratch and consume the
result in a separate host module. Check how the caller identifies the
operation, how many distinct types it chooses, how many times it must
write them and which facts the receiver or method already supplies.
Check inference with the host compiler. Include a repeated type and
two independently chosen types with the same runtime representation.
Include names typed only in builders, explicit annotations or generic
calls. Compare two operations with the same layout. Explain whether
callers would expect to reuse a value between them in this language
and context. Either shared or operation-specific types can be appropriate.
Check that promised conversions still work. Also try the same name in
different modules and competing names in both orders of sealed history.
In a flat scope, repeat a common operation across several modules. Flag
a run of nearly identical suffixes when useful context would distinguish
the owners. Add a second use of a once unique layout and remove a use
of a shared one. Recompile the earlier client and check type identity,
including any aliases, against the signature contract.

Read a generated signature as a caller would see it in an editor. Follow each
displayed parameter name back to the argument it describes, including when the
host omits a Unit argument or combines several call stages. A call can still
typecheck when two parameter hints are swapped.
For compiled packages, check the names exposed to an external consumer of
the normal packaged artifact. Building a test client with extra compiler
options can preserve metadata that the shipped package loses.
Where a target renders product and sum aliases differently, check both.
Where a target can use a written type alias in a signature, compare an
argument and result that use that alias with an anonymous shape of the same
structure. Check what each signature displays. Assignability alone can hide
redundant public names.

For a redesign, compare the public surface before and after for every affected
backend. For each replaced operation, look for the old spelling in generated
exports, wrapper types, overloads, aliases, factories and completion-visible
members. Trace any remnants to their emitters, shared plans, runner code,
fixtures, specs and host guides. Search by what the operation does as well as
by its old name. Report a duplicate unless a current compatibility requirement
or a distinct host use justifies both paths. Exercise that use where one is
claimed. Preserve tests for the underlying behavior on the replacement API.
For example, compare a native initializer with a generated factory and ask
whether a host ever needs the factory to construct the same value. Check
opening an existential separately when that operation requires a continuation.

Check that available native type and module capabilities actually simplify
host authoring. Where they directly express the boundary relationship, report
avoidable public encodings or scaffolding even if they type-check. Require a
semantic justification for remaining ceremony, distinguishing necessary
ownership/effect/staging behavior from emitter implementation convenience.
Apply [Compare native representations](../../topics/emit.md#compare-native-representations):
check that the relevant native tuple/record/variant alternatives were considered
through construction, access and pattern matching as well as generic use.
For a row with meaningful source fields, require an actual ordinary named
construction/access workflow; a named alias over positional fields or a private
carrier's successful generic proof alone is insufficient. Check named APIs and
their generic interoperability together, rather than treating named access as
an optional cosmetic follow-up.
Report an omitted plausible native alternative or a private-runtime limitation
presented as a host-language impossibility. A direct assignment probe alone
does not establish compatibility inside opaque generic containers. Compare
similar backend capabilities and require reasons for different realizations.
For a language-driven workaround, check its recorded constraint and baseline
in the canonical
[host-language constraint inventory](../../../evidence/backend-decisions.md#host-language-constraints-and-reconsideration)
against current primary upstream sources under
[`Revisiting host-language workarounds`](../../topics/emit.md#revisiting-host-language-workarounds).
Check whether a documented reconsideration condition has occurred; flag an
obsolete limitation claim even when output still compiles. Distinguish a newer
stable capability from an unshipped proposal, and a baseline restriction from a
language-wide restriction. A workaround absent from that inventory, missing
rationale or speculative evolution claims
are findings; a newly available capability does not itself authorize an API or
baseline change. Where recommending a newer baseline, apply that topic's
candidate-version and add-versus-raise comparisons and whole-backend improvement
review, and report the retained support and costs.
Check that backends use the shared collision-directed naming machinery, with
native scope/equivalence adapters rather than separate historical algorithms.
Exercise a past collision after its competitor is removed, a collision with
an earlier fallback name, and withdrawal followed by reintroduction of the
disambiguated entry, including an admitted removal and re-addition within one
recorded version. Check that the survivor retains its allocation while a
reintroduced entry starts a fresh allocation episode. Require integrated
evidence; a standalone allocation model does not establish backend conformance.
For shortened source-derived public names or module paths, require a genuine
documented native constraint and check the complete encoded identifier or
output path, including generated overhead. Report cosmetic shortening limits
and machine-dependent public renaming. Check explicit collision handling and
cross-artifact identity obligations rather than assuming short hashes are
unique. Distinguish private helper naming from user-chosen source names.
Compare the host spelling just inside and just outside the limit. Flag a
lost source name, moved declaration, or empty namespace when shortening
one component would have preserved the caller's path.

For each distinct public facade policy, record a short complete host workflow
and corresponding public declaration excerpt, the native alternative
considered, and the reason for remaining ceremony. Cover providing capabilities,
creating a package, calling exports, constructing and inspecting data, and
passing or retaining callbacks in both directions; select representative
generic, staged, recursive, existential and collision cases where the policy
differs. Reuse existing independent hosts and runner evidence. Record
source/artifact identities, target baseline, evidence actually executed, and
the explicit usability disposition; a source-only review does not establish
native execution. Apply emit's reporting duty regardless of Host API stability.

For a changed build, installation, or naming path, apply
[Package namespace](../../topics/emit.md#package-namespace). Trace each
configured name through the exact dependency declaration, import, and call
that consume it. Vary one field at a time where native dimensions are
independent. Follow any ordinary override through the delivered artifact
and confirm that source symbols and unrelated dimensions retain their
documented names. Report a field with no native consumer, a manufactured
collision caused by name flattening or redundant branding, and any local
build, checker override, or source-layout shortcut credited as installed
or distributed evidence.

Try ordinary file discovery from the documented roots in both
[output modes](../../topics/emit.md#target-output-modes), even if the
guide or runner lists files explicitly. Does a source glob pick up a manifest?
Can an enclosing build or IDE add a dependency's sources to the
application target? Try a name that puts sources in a directory the host
skips or treats as tests, resources or build output, if possible.
Inspect each target's inputs and the contents of the delivered package
even when the client works. Check that the guide explains any exclusions
the application developer must configure.

For a reported native name restriction, follow the generated artifact through
the lookup or loading step that exposes it. Check an ordinary conflicting
example and a nearby valid name. Verify the proposed scope and diagnostic
against the [package namespace guidance](../../topics/emit.md#package-namespace)
and compare other backends with the same host-author problem.
Check the documented default workflow on every supported platform. When a
restriction differs by platform, verify that the same target configuration
produces a default usable on all of them. Trace an explicit choice through
the diagnostic and the emitted artifact. Record which platforms ran a native
client, which have authoritative platform evidence, and which remain unverified.
Inspect source, native build and installed layouts at each directory level.
Check whether case-insensitive lookup merges distinct directories, overwrites
a sibling file or places a file where a directory is required. Include support
artifacts sharing the destination. Verify that an intentional shared directory
still works and that an unrelated neighboring spelling remains available when
that distinction matters.
For explicitly configurable dependency identities, try a plausible spelling
the native dependency manager rejects in a real consumer, alongside an
accepted neighbor. A successful producer build can write an unusable manifest.

For a source-derived public interface, include a representative direct build
and a build from independently reparsed Kio' with the same package inputs.
Exercise the declaration affected by the change, including a retained
signature when it supplies the name. See the
[phase-boundary audit](../audit-surface-forms-survival/SKILL.md#phase-boundary-side-channels).

Prefer a fixed independent runner protocol and cross-implementation golden for
public conformance and runtime behavior. It uses the documented interface and
ordinary host tooling, so an incompatible facade fails without golden-owned
source scraping. A conforming runner can faithfully automate an awkward
interface; passing it does not establish human usability. Record a separate
human-usability verdict from the actual public declarations and independently
authored host workflow. Identify any step a host programmer would routinely
wrap to make a common task pleasant. Show the call they would prefer and
what that spelling can express. Report avoidable friction when the generated
interface can offer it directly while preserving the contract.
Where the host supports it, publish an inferred result from a client
library and check the resulting interface from a second client. Compare
importable values with the runtime module. Try to use a private operation
through the published type and verify the rejection.
Change an ordinary detail that the example makes easy. Remove the field
names, add a nearby declaration or use two arguments of the same type.
Check the values the caller actually gets. After an addition, try the
unchanged client. Distinguish provisional names from those protected by
sealed history. Compare the entire task with the native alternative,
including setup, imports and later reuse. Flag avoidable friction even when
a specification requires it. Changing that contract still needs approval.

Inspect what a successful host build reports. Where a check claims to catch
warnings, verify that a representative warning in the relevant phase would
reach it. Check what any suppression hides, including across unrelated
declarations. Distinguish warnings on ordinary use from intentional
diagnostics for deprecated or invalid calls. Report avoidable generated
warnings and overbroad suppressions as findings. Identify any unobserved
build phase that prevents a verdict.

Include an ordinary, independently written callback implementation and a typed
local variable where the backend offers a checked interface. Verify both with
the native checker. See the [host-facing workflow](../../topics/emit.md#runtime-model--the-body-and-the-ffi-skin).
Where hosts select types individually, add an unrelated host type to a package
and compile the original value annotation, constructor and pattern match.
Adding the selection to the package handle should suffice for a value whose
representation and nominal identity are independent of that selection.
Inspect the module’s public member list as well as the hand-written calls.
For large families of generated helpers, count them in a representative
package and trace the distinct operations they provide. Check whether
type-safe shared operations can serve repeated uses.
Where hosts implement generic callbacks, read a complete implementation
signature as well as its call. Check how the host names the callback argument
and the value returned by specialization, including names shown by completion.
The golden passes the output directory opaquely; it is not the place for
case-owned host imports, native compilation, or generated-file inspection.
Use backend-first `test-data/emissions/<backend>/*/HOST_INTERFACE` evidence only
for a backend-specific public-host fact that the runner cannot naturally and
independently demonstrate. An `ARTIFACT_SHAPE` emission corroborates only a
durable spec- or measurement-backed filesystem fact, not facade usability.
An emission duplicating a runner-proven contract is misplaced; emissions never
satisfy a backend-completeness runtime cell.

For hosts with optional static typing, apply
[Optional static typing and runtime erasure](../../topics/emit.md#optional-static-typing-and-runtime-erasure).
Check the default support decision against actual ordinary/typed generic and
cross-package host examples and the host's development culture, including
idiomatic dynamic authoring. Assess narrow casts, erasure, or suppressions by
their stated trust boundary and valid/invalid evidence, not a blanket ban or a
claim that they make the backend easier to implement. Report decisions that
weaken host guarantees or usability solely for emitter convenience.
Encoded names as ordinary host spellings, or checker-driven scaffolding without
a host-usability justification, remain usability findings. Exceptional
collision-proof fallback names retain the rule below. For erased dynamic
runtimes, trace emitted generic argument positions and their consumers
separately from static declarations.
Do not mistake nullary effect-preserving stages, known-shape guards, or nominal
seals for runtime generic arguments, or accept reification merely to make the
static skin type-check.

Cover enough of the boundary matrix to expose each naming and organization
policy: module-qualified host functions and types, duplicate leaves in
different modules, anonymous products and sums, explicit newtypes with each
constructor/projector visibility shape, and parametric/recursive/existential
forms where the backend presents them publicly. Inspect both directions across
the boundary. A fixed protocol driver authored from the backend spec and
compiled or loaded by ordinary host tooling is representative public-interface
evidence; it must not tolerate an API a person reasonably could not use.
Host-guide snippets corroborate normal authoring. Require separate
`HOST_INTERFACE` evidence only for a public relationship the fixed runner
cannot naturally express; both missing needed evidence and redundant emission
evidence are findings.

Apply the [Kio-to-Kio identity check](../../topics/emit.md#kio-to-kio-identity-check)
to shared policy, including factory/handle requirements, public naming,
nominal/structural mapping, generic witnesses and call-stage compaction. Show a
small Kio interface before and after applying the rule; a required change is a
finding unless the rule has a real host-capability or integration precondition
absent in Kio. Check the written scope rather than assuming intended exceptions.
Keep policy conformance separate from native-backend test results and Kio'
round trips; this check does not require implementing another backend.

Audit [Nominal values and structural host views](../../topics/emit.md#nominal-values-and-structural-host-views)
as separate occurrences, not one backend-wide nominality verdict. Inspect a
named record and sum, two standalone same-payload nominals, restricted members,
and host-selected types sharing a native binding. Check same-leaf declarations
both within one row and in separate values: local key disambiguation does not
prove global nominal distinction. Follow these values through a generic call,
a callback and an opaque host container; report incompatible representations
and attempts to map an opaque container. Include generic projection and
reconstruction of a nominal row component also used standalone and under
`F[T]`; testing only an identity function on the whole row is insufficient.
Distinguish unnecessary native value brands from required exact-selection
witnesses when host declarations share a native binding.
Record which invalid uses the native
checker rejects and which remain documented host obligations. Flag both lost
contractual protection and unnecessary wrapping that obstructs ordinary host
record construction or inspection. A spec conflict is unresolved authority,
not permission to choose either representation. Use focused existing evidence
where it covers these cases; this is not a requirement for duplicate fixtures.

Audit [construction and inspection capabilities](../../topics/emit.md#preserve-construction-and-inspection-capabilities)
independently of nominal static distinctions. Cover public/public,
public/private, private/public and private/private members using the existing
applicable fixtures. In a mixed row or sum, attempt to read a hidden payload
through a field, pattern or decomposition helper, and to fabricate a value
with a hidden constructor through an initializer, mutation or reconstruction
helper. Exercise public extension points that participate in these operations. Where
the host allows external conformances, subclasses, or caller-supplied witnesses,
try using one from a separate consumer to obtain a generated constructor or
projector for a real declaration that keeps that member private. Check that
the generated operation derives authority from the Kio declaration and that
the corresponding authorized path still works.
Follow equivalent casts and tuple/sum conversions in both directions;
merely omitting `mk` or `get` does not prove that the operation is unavailable.
Check that an opaque component can still be passed and reused normally.
Where the host can default-initialize a value without invoking a constructor,
check whether the resulting value can stand in for a Kio nominal with a
private constructor, both directly and inside a sum. Include a genuinely
constructed value carrying the host's zero
or null payload as a control when the payload type admits it.
Separate ordinary API violations from deliberate unsafe, reflective or
private-internal access. Record source findings and executed negative controls
separately for every applicable backend, including dynamic hosts.

For per-instance state, check ordinary disposal, including with an empty
host. Follow each distinct retention path through an escaped receiver or
callback. Can it still use its original instance? Can that same state be
reclaimed after the last client lets go? Evidence about call routing alone
cannot establish release.

For reorganized host providers, compare capture versus live lookup, accessor
counts/order and initialization timing with the contract and prior behavior.
For hosts with native method receivers, use an ordinary method that reads
its instance state. Include two required methods from one provider when its
lookup can have effects.
An ownership or naming change must not silently replace callbacks or adapters
observed on later calls. Do not apply Kio shared-data immutability to arbitrary
host capability objects.

Establish the backend's selected stable public language floor independently of
its family and private body representation. For every public relationship,
check whether a capability in that floor's GA/final stable surface, available
through stable defaults or an ordinary stable source pragma, manifest/edition
declaration, or language mode named by the floor, can state the relationship
across the generated package/module boundary in every runtime/toolchain class
the backend contract admits. When it can express the relationship with a
usable host interface, erasing it or requiring public casts is a finding even
if an older host release could not express it or the backend stores values
in a private universal carrier. Apply the host-usability and trust-boundary
judgment above when exact expression requires disproportionate host-side
ceremony; this does not waive any existing authorized static guarantee.
Preview, experimental, release-candidate, nightly-only, unstable
feature-gated, or experiment-only opt-in capabilities do not establish
applicability. A suspected better host mechanism is evidence, not authority for
a new public contract; report an unresolved contract decision when the
effective authorized behavior does not settle the change.

Audit native parameter grouping separately from normalized Kio type equality.
Use [`ai/topics/emit.md`](../../topics/emit.md) § Semantic slots and native
parameter grouping: compile independent split-versus-product host calls and
check callback, returned-stage, and substituted-Unit controls in both adapter
directions. Equal semantic signatures do not prove equal native function types;
nor does family membership justify flattening a written product parameter.
Any host-specific arity-limit shell must realize the same semantic stages and
effect timing. Require evidence for the actual native surface, not only a
runner that adapts both sides to the emitter's current argument list.

Check [generic substitution under opaque constructors](../../../specs/backends/README.md#generic-substitution-and-opaque-constructors)
with values originating on both sides of the boundary. A round trip of an
unchanged Kio-origin payload does not prove that a host-created public product,
sum, nominal value or callable works when returned through a generic operation.
Exercise actual construction and consumption through the documented interface,
including compound type arguments and retained/returned callable stages.
Where Kio can construct a compound value, store it with the host and read it
in a separate generic call, exercise that path as well. Construct the value
before the reading call supplies its type arguments. Include independently
hidden component types when they affect how the backend recovers the public value.
Check the same section's native generic identity contract with ordinary
host-created structural, nominal, opaque-application and callable inputs where
admitted by the backend. Use the ordinary native call and closure surface where
the host expresses the full scheme; flag a caller's extra codec/index choice or
callable wrapper required only by private storage. An identity-only shortcut
does not discharge other generic schemes. Compare any claimed native
limitation against the actual scheme and the Kio-to-Kio policy check.
Adapters must not inspect an opaque constructor or assume it can map its
contents. For statically checked host interfaces, verify the full generic
relationship as well as runtime behavior: selecting a callable's type argument fixes subsequent
uses, and both sum indices remain intact under an invariant container. An erased
success or two separately compilable concrete examples cannot establish that
relationship. Apply the universal [shared-data contract](../../../specs/backends/README.md#10-shared-data-stays-unchanged)
through each backend's documented representation. Flag fresh-snapshot promises
or tests relying on mutation of shared Kio data. Distinguish those from valid
host-managed state changes: retaining a mutable box is allowed, while changing
a Kio tuple stored in that box is not. Check retained callbacks and generic
containers. Apply [host-value responsibility](../../../specs/backends/README.md#11-host-values-satisfy-their-declared-types):
flag general validators or promises of early rejection in ordinary builds.
For [checked host calls](../../../specs/backends/README.md#checked-host-calls),
verify JS and TS share runtime behavior and Python checks role conversions
without extra adapter calls. Compare both settings across output modes,
including warm switches. Check alias changes on return and re-entry, callback
arguments and results, unwind, retained calls and separate instances.
Pass callbacks and type stages repeatedly between independent module loads.
Check bounded stack use, each instance’s observations and a host proxy’s
own call behavior. For every backend accepting `runtime_checks host_boundary`,
find the [paired host case](../../../test-data/emissions/README.md#host_interface).
Verify it runs both artifacts and checks valid results and observable calls
against an independent expectation. Look for a checked-only failure control.
Require evidence from that case even when the CI sample missed it.
Verify other targets reject the option. Retain
required conversions and authorized opaque-payload access, and do not treat
callable invocation as effect-free.

Audit [conversion placement](../../topics/emit.md#conversion-placement-and-cost)
through concrete recovery and subsequent use or re-escape. Include an equivalent
direct-use/helper-use pair where a representation or access contract applies:
an ordinary Kio helper must not accidentally supply the only required boundary
protection. Check arguments and results for calls initiated on either side,
including later callback invocations. Do not infer safety from an unchanged
Kio-origin round trip or require defensive copying that the shared-data contract
does not promise.

For generated names, check the host's actual identifier and artifact-path
limits, including wide products, sums and polymorphic interfaces where
applicable. Follow the shared bounded-mint guidance in
[`ai/topics/emit.md`](../../topics/emit.md); do not impose Rust's private or
Java's public budget on unlike codecs. Require native artifact evidence for
the specified limit and independent collision checks for distinct identities.

For static-only support declarations, apply
[`specs/backends/README.md` § Shared static type declarations](../../../specs/backends/README.md#shared-static-type-declarations).
Check independent complete outputs, overlapping and disjoint definitions in
either package search order, structural type identity, and distinct nominal owners.
Report unnecessary adapter or identity machinery introduced solely to keep
common static declarations package-local; do not mistake necessary runtime
staging, ownership, or stack-safety machinery for a consequence of that layout.

Apply [Package namespace](../../topics/emit.md#package-namespace) to generated
runtime/support naming: inspect emitted namespaces, types and operations,
including host-facing codecs and protocols, for version tags. Classify numeric
names by their meaning rather than treating every number as a version.

Report a finding when, despite compiling correctly, the facade:

- flattens unrelated module- or declaration-owned nominal types into one
  package-wide bucket when the host has a natural namespace mechanism;
- makes encoded paths, hashes, ordinal suffixes, or other opaque generated
  identities the ordinary spelling instead of a documented readable facade
  (a collision-proof fallback used only when needed is fine);
- leaks an erased-body carrier (`Any`, `Object`, `any`, unchecked casts) into a
  statically typed public signature without a host-language necessity;
- requires generated-source inspection, private metadata, or string-keyed
  lookup to discover a public entry that the host's normal type/module system
  can expose;
- uses casing, ownership, construction/projection, sum/product, or namespace
  conventions materially unlike idiomatic code in that host language without a
  concrete host-language reason; or
- presents a polished documentation helper while the actual emitted facade it
  wraps remains substantially worse.

Usability does not license a contract change or subjective cosmetic churn.
State the concrete host-author operation that is awkward or undiscoverable,
show the emitted spelling/call site, and identify the simpler host-native
organization that preserves Kio identity, additivity, and collision freedom.
If no such improvement exists, do not report taste as a defect. A serious
concrete host-authoring burden with an unproved remedy remains an open
investigation; uncertainty about its replacement is not a clean usability
verdict.

Apply [Proportionate naming limits](../../topics/emit.md#proportionate-naming-limits):
separate generator amplification on ordinary inputs from extreme supplied names,
and flag public options or lasting machinery justified only by a stress case.
Preserve existing correctness and contract obligations in the recommended repair.

### Check proof coverage against the current emitter

For each target, apply the [proof obligations](../../topics/emit.md#backend-proof-obligations).
Compare the compiler's backend inventory with the observed projection
and dispatch results. A missing reader, a duplicated result in place of
another target or an omitted mode must fail the comparison.
Start at the current production entry points and follow each changed path
through body generation, native names, packaging, declarations and runtime
support. Compare them with the [emitter map](../../../verification/lean/KioSurface/Backend.md).
Check the required proof form and the assumptions at each caller. Flag a
bypass, a stale proof, an untested target or reliance on host typechecking
alone. Distinguish a proof of when an optimization fires from the proof of
its semantics. Check ordinary and opt-in modes separately.

## 4. Cross-backend decision propagation

For [Boolean and branch recovery](../../topics/emit.md#native-boolean-and-branch-recovery),
classify each backend by its actual Boolean body representation. Check both
inline operands and opaque callbacks, eager factory order, and returned exact
carriers. A tagged custom carrier whose truth equality ignores the tag must
retain that tag on a skipped branch; asserting only truth is insufficient.
Do not infer primitive Boolean representation from a family label or a
`role(bool)` annotation. Inspect the selected recovered child in serialized
runtimes as well as native emitter output, and distinguish necessary expression
wrappers from avoidable branch closures.

Build the candidate set from every normative shared heading in
`specs/backends/README.md` (including every `**Applies when:**` clause), plus
each backend-local rule or defect whose cause may be reusable, especially one
added or changed in the audited range. For each candidate:

1. **Classify authority first.** A baseline spec plus specific user authority
   may settle observable behavior. An emitter, test, audit finding, or
   similarity among peers is evidence only. Report an ambiguity instead of
   turning it into a contract or a cross-backend repair.
   Apply the [decision rule](../../topics/emit.md#new-assumptions-about-a-host)
   to changes in demand, captures, dispatch and static or runtime checking.
   Flag a new assumption without prior consultation even when signatures
   match. Verify that the same premises hold for each peer.
2. **Restate the backend-neutral law and semantic predicate.** Classify it as
   universal, capability-cohort, genuinely family-common after independent
   agreement, or backend-specific host syntax/integration. The cohort may
   cross family boundaries.
3. **Enumerate every shipping backend and semantically distinct occurrence**
   to which the predicate may apply. Record the canonical applicability,
   conformance, and evidence columns from `ai/topics/emit.md` § Decision record
   and propagation gate. Do not infer a row from family membership or from the
   mechanism used by the backend that exposed the rule.
   Put equivalent host calls side by side and trace any difference through
   the shared plan and the emitters. Record the native language rule or the
   specific benefit to callers that accounts for each meaningful difference.
   Report unexplained divergence even when each backend passes its own tests.
4. **Check placement and closure.** A current host-observable shared law lives
   in the README, with each backend page referencing it and recording only its
   host realization. Shared implementation policy and planning live at the
   same semantic level; host syntax stays local. Public specs state only
   implemented current behavior. An applicable row closes only with
   conformance and complete-workflow evidence; a non-applicable row needs a
   predicate proof.
   Trace actual consumers of the shared semantic plan: parallel per-backend
   implementations of the same substitution, shape or call-stage policy are
   not reuse merely because their outputs agree. Host capabilities and
   ownership differences must be explicit inputs or justified local
   realizations, not a reason to duplicate otherwise common decisions.
   For a changed shared decision, search its callers and search independently
   for other code answering the same question. Check live, historical and
   generated-helper paths where applicable. Exercise an input where a local
   copy could give a different answer. Verify that the authoring topic leads
   a new backend author to the shared owner.

A missing row, a family conclusion without member evidence, a reusable law
left only in one emitter/page, a shared rule copied across per-backend pages,
or an unresolved/incremental row presented as overall completion is a finding.

### Evaluate the authoring guidance

Review the instructions from the perspective of someone adding a backend.
Use [Human-centered host interfaces](../../../DESIGN.md#human-centered-host-interfaces)
as the standard for judging the shared and backend-specific instructions.

Compare the [evidence on host API ergonomics](../../../evidence/host-api-ergonomics.md)
with the actual workflows examined in § 3. Follow the relevant links and
check that the clients still use the claimed interface and exercise the
stated distinction. Look for an approach in current code that an author
would miss by starting from the comparisons. Flag stale examples, missing
alternatives and claims broader than their evidence.

- **Soundness.** Start with the advice an author would actually find. Apply
  it to a representative host call and to a target where a relevant language
  constraint differs. Check the predicted API against the public contract
  and against the experience of writing the call in each host. Report advice
  that leads to a broken or awkward API, or rules out a better native one.
  For a conflict, quote the instruction and show the caller code it produces.
  Compare the more natural host spelling and identify any semantic, privacy,
  or host-language constraint that requires the difference.
- **Completeness.** Start independently with the host code examined in § 3
  and the differences found in § 4. For each material decision, follow the
  new-backend authoring path to the principle, contract, or approved shared
  implementation that helps an author make it. Flag decisions that depend
  on knowing the history of a particular emitter. A deliberate
  target-specific choice is covered when an author can identify what to
  compare and how to validate the result.
- **Target options.** Compare the [per-target keys](../../../specs/package.md#per-target-keys)
  and backend specs with [`BuildTarget`](../../../kio-rs/src/build_target.rs)
  and the code that consumes each setting. Include nested options and
  language-specific choices. For a new option, reconstruct the host task
  and check the assessment of every other backend. Challenge a narrow scope
  with a peer that could benefit even if its current contract has no such
  option. Follow [`add-backend`](../add-backend/SKILL.md) from scratch and
  check whether its [guidance](../../topics/emit.md#target-options) would
  surface each option for a new host with the same need. Flag missed
  options, stale requirements, exclusions based only on language or family,
  and tests that cannot distinguish an override from an ignored setting
  when the contract specifies a difference.

For substantive changes, check the review record from both the proposal
and the emitted artifact. Look for an independent attempt to disprove an
assumption about the usual host workflow or to exercise a simpler native
alternative, and verify how the resulting finding was resolved. Reuse that
host example to check the revised instruction.

For material findings, challenge the [causal analysis](../../topics/emit.md#decision-record-and-propagation-gate).
Would the proposed prevention have exposed the problem? Try the same
task under different host constraints. Identify any remaining gap in
the implementation, checks or instructions.

Give the guidance its own verdict. Cite the host examples, the instructions
used, and any missing or misleading step. Repair the owning guidance or its
pointer and repeat the example that exposed the gap. A working pointer to
tested shared code can cover the details of a decision.

## 5. Cross-page consistency

For the shared deprecated-host-items law, inventory every public declaration
by live or history-only provenance independently of family. Verify live
dominance, a recognized deprecation marker on the complete emitted
history-only closure, genuine optionality for a current host (including type
and generic selection), and exclusion from loader/runtime/package execution.
Verify incompatible same-identity declaration epochs do not merge or select by
encounter order: live wins, while every affected retained root and closure is
omitted under matching concrete caveats. If a target cannot retain an old
spelling under all four constraints, verify it likewise omits the shim and
publishes the concrete source-compatibility caveat instead.

Walk all per-backend pages in the same family and all peers selected by the
same semantic predicate. Pages in one family should realize its defining
constraints consistently; peers in a cross-family capability cohort should
reference the same semantic law while documenting their own host syntax. An
unexplained disagreement on the same construct is a finding, but identical
syntax is not required.

Once a family has two or more shipping members and shared idioms start to repeat, the family deserves its own page under `specs/backends/families/<name>.md`. The audit doesn't enforce that page exists, but it surfaces the repetition as a refactor candidate.

## 6. New family rows

If a new family row has been added to the README's Language families table since the last audit (`git log -p specs/backends/README.md | grep -A 5 "Language families"` or similar), check:

- At least one shipping per-backend page declares the new family. An empty row
  presents an unbuilt public family as current and is a finding under
  AGENTS.md § Universal rules — Public proposals belong in GitHub Issues.
- If the new family's defining traits overlap heavily with an existing family, surface the overlap — the taxonomy refinement may have introduced redundancy.

## 7. Stale family declarations

If a per-backend page declares a family that the README no longer lists (the family was renamed, merged, or split), the page's declaration is stale. Surface so the page can update its declaration to the new family name.

## How to report

Group findings into:

1. **Missing family declarations** — per-backend pages without a `Family:` line.
2. **Mismatched family declarations** — pages declaring a family that doesn't match the README's table.
3. **Undeclared family members** — pages whose family the README lists but they don't declare themselves.
4. **Silent or contract-weakening divergences** — per-backend pages that diverge from their family idioms without mutual citation, or label an unsupported, omitted, or degraded Kio feature as a family divergence.
5. **Human-usability failures** — public facades that compile but are
   materially opaque, flattened, cast-heavy, undiscoverable, or non-idiomatic
   for a normal host author, including public erasure of a relationship the
   selected stable language floor can express, or missing either representative
   independent host evidence or an explicit usability verdict. Apply § 3's
   evidence-placement rules; an emission is not required when the runner
   already independently demonstrates the public relationship.
6. **Unpropagated semantic decisions** — missing backend/occurrence rows,
   family-inferred applicability, shared laws left local or copied instead of
   referenced, misplaced shared code/spec policy, incomplete evidence, and
   residual work presented as closure.
7. **Cross-page inconsistencies** — same-family or same-predicate peers handling the same construct differently without justification.
8. **Empty/aspirational family rows** — README rows with no shipping member;
   these are findings, not admissible placeholders.
9. **Stale family declarations** — pages declaring a family the README no longer lists.

For each finding, cite the per-backend page, the relevant section, and the line
in `specs/backends/README.md` if applicable. Include the human-usability verdict,
remaining necessity arguments and current evidence gaps from § 3, distinguishing
confirmed burdens from proposed replacements and executed evidence from source
review.

**Default: report only.** If invoked with a fix-it directive, follow [`ai/topics/audit-fix-mode.md`](../../topics/audit-fix-mode.md).
