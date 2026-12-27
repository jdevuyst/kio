---
name: audit-runner-host-fidelity
description: Verify each backend test runner constructs the host and invokes the package as a real host would, conforming to the authoritative backend spec without contradicting its host guide
allowed-tools: Read, Grep, Glob, Bash
---

# Runner host-integration fidelity audit

The per-backend test runners under [`ci/infra/kio-test-runner-rs/`](../../../ci/infra/kio-test-runner-rs/) are the executable stand-in for a real host: pointed at a `kio build` artifact, each one brings the package online and calls into it. For the corpus to mean anything, a runner must do this **the way a documented host author would** — implement the published host trait / record, instantiate through the published factory, and navigate the published package surface — not through a private constructor, an internal symbol, or an undocumented shortcut. If the runner integrates the package in a way a real host couldn't, a passing golden no longer proves the *documented* integration works.

This skill checks the runner's host-construction **technique** against the two host-facing contracts:

- **[`specs/backends/<lang>.md`](../../../specs/backends/) is authoritative.** Its § Loading the package, § Host record contract, § Package API, and § Item naming define how a host stands the package up and reaches it. A runner technique with no backing here is a finding. The audience of these pages is a host author, not a codegen maintainer — see [`ai/topics/specs.md` § What goes into a backend spec](../../topics/specs.md).
- **[`docs/hosts/<lang>.md`](../../../docs/hosts/) is the narrative companion.** It may legitimately *omit* detail — a host author can read the generated crate / module or fall through to the spec. So an omission is **never** a finding. A concrete claim it makes that **contradicts** the spec or the emitter is — per [`ai/topics/docs.md`](../../topics/docs.md) ("if `docs/` and `specs/` diverge, `docs/` is the bug").

**Not** this skill's job (covered elsewhere, cross-reference to avoid double-reporting):

- Whether the runner *reads* `kio build` output, and whether each named
  protocol remains the sole semantic authority for its complete host types,
  host functions, native fixtures and bodies, exports, and execution —
  [`audit-test-strategy`](../audit-test-strategy/SKILL.md) § Runner
  independence and § Runner-protocol parity. This skill assumes independence
  holds and asks the orthogonal question: given that complete protocol-owned
  contract, does the runner *build the host and call the package* the
  documented way?
- Whether the **emitter** behaviorally conforms to `specs/backends/<lang>.md` (spec says X, emitter does Y) — [`audit-spec-drift`](../audit-spec-drift/SKILL.md) § 7 Per-backend specs. This skill is the host-boundary complement: its § 2 below compares the mangler *transform* across runner ↔ emitter ↔ spec ↔ docs, which catches a description that is mechanically wrong yet output-equivalent on today's legal inputs (the "lower-cased" class) — a drift a behavioral spec→impl check passes over because both sides still produce `app__print`.

Check [CI independence](../../topics/ci-development.md#check-the-dependency-boundary)
before crediting agreement between a runner and the compiler. Trace
namespace tables, ABI rules and package descriptors to their sources.
Make sure the runner can detect a wrong emitted name even if the compiler
uses the same wrong name everywhere. For Python, compare the
[runner inventory](../../../ci/infra/kio-test-runner-rs/src/shared/python-stdlib.txt)
with the union of the specified CPython inventories. Test a standard
module name on a platform where the module is unavailable. Check that
an explicit override still wins.

Exercise the [native JS path](../../topics/ci-development.md#run-a-named-javascript-golden).
Compare the same runner against the shell harness on identical cases.
Verify the real invocation, including explicit namespace selection, input
and exit status. Include a wrong expected value as a negative control.

Check [baseline coverage](../../topics/ci-development.md#baseline-coverage)
against the compiler before assessing individual runners. For each
generation compare the declared execution method with the program that
actually consumed the artifact. Check shared runtimes and any driver
requirements separately. For JS and TS distinguish the emitted ECMAScript
edition, embedded QuickJS execution, TypeScript declaration checking and
independent Node host tests. A passing inventory check alone cannot
establish runtime compatibility.

Replay a seeded case from the [pool resolution tests](../../../ci/tests/resolution.rs).
Remove a required pin but leave a local compiler at the same version.
Check that strict selection fails before any draw. Compare a named
version with the executable that actually runs the case. A matching
version in a preview is insufficient evidence.

Use the [local discovery check](../../topics/ci-development.md#check-local-discovery)
to compare the compatible inventory with installed tools. Try a broken
companion beside the compiler and a working one elsewhere. Confirm the
worker can use the reported combination without shadowing the compiler.
Check that an incompatible release is absent from the candidate list.

A conforming runner can expose a poor public design. Trace a representative
complete host workflow from capability setup through package creation, export
calls and data/callback use, and compare its public declarations with the
human-usability record in
[`audit-backend-family-conformance`](../audit-backend-family-conformance/SKILL.md)
§ 3. Report concrete host-authoring burdens there, even when runner, spec and
emitter agree; protocol parity and successful native execution are not a
usability verdict. Reuse existing host evidence rather than duplicating it.

Anchor: [`AGENTS.md` § Pointer set](../../../AGENTS.md) →
[`ci/infra/kio-test-runner-rs/README.md`](../../../ci/infra/kio-test-runner-rs/README.md)
(§ The protocol model and § What runners read from emitted artifacts), plus
the per-backend contracts above and the independent fixed-host contract in
[`test-data/emissions/README.md`](../../../test-data/emissions/README.md).

**Read first:** the runner README, then the shipping-backend list from [`specs/backends/README.md`](../../../specs/backends/README.md) § Backend pages — read it at run time; do not hardcode. **Every shipping backend's runner is in scope**: one runner bin per backend under [`ci/infra/kio-test-runner-rs/src/bin/`](../../../ci/infra/kio-test-runner-rs/src/bin/) plus the shared helpers in `src/shared/`, checked against that backend's `specs/backends/<lang>.md` and `docs/hosts/<lang>.md`. Apply §§ 1–7 to each backend; Rust and JS are the worked examples threaded through the sections — the Rust driver is synthesized in [`build_driver`](../../../ci/infra/kio-test-runner-rs/src/bin/kio-test-runner-rust.rs), the JS host record in [`build_host_record_expression`](../../../ci/infra/kio-test-runner-rs/src/shared/js_exec.rs). For every other backend, locate the same two sites in its runner (the driver/host-construction synthesis and the host record/impl builder) and ask the same questions.

Compare documented protocol variants with their complete registered types,
functions and exports. Check the bridge modules and stdin requirements too.
A variant can omit more functions than its name suggests.

## 1. Factory / entrypoint parity

For a current package, the runner implements, provides, and selects live host
items only. A retained-history default may remain in the generated facade, but
the runner must not override it, choose a retained type/generic binding, or
otherwise mask a history-derived obligation that a real new host would face.

The runner must bring the package online only through the **published** factory and implement the **published** host interface.

- **Rust** (`build_driver`, the `driver.rs` template it `format!`s). The generated driver must:
  - Implement each live `<crate>::host::<owner path>::Host` trait for
    `StubHost`. Its associated types and methods belong to that owner. The
    aggregate `<crate>::host::Host` trait is provided for conforming hosts
    (`specs/backends/rust.md` § 2. Implement the host interface).
  - Construct via `<crate>::create(StubHost)` (`specs/backends/rust.md`
    § 3. Instantiate and invoke).
  - **Finding:** the driver implements a non-`host` trait or accesses
    `crate::__kio_runtime::…` or private `crate::shapes` state to set up a host.
    Published `crate::shapes::…` aliases remain available for parameter types.

- **JS and TS** (`build_host_record_expression` and the factory call site).
  Use the module's `create(host)` export with a plain namespaced host
  record. QuickJS global callables such as `__kio_host_print__` supply
  host behavior through that record. Access to the package's frozen
  internal host record or evaluated-module internals is a finding.
- **Python** (the host driver script and the factory call site).
  Use the module's `create(host)` with the published protocol host object.
- For JS, TS, Python, and Rust coexistence, each package supplies the
  same factory spelling from its own scope. The host can bind two
  factories with ordinary import aliases.

- **Every other backend** — the same two checks against its own published contract (`specs/backends/<lang>.md` § 2. Implement the host interface / § 3. Instantiate and invoke): the runner must implement the published host construct and instantiate only through the published factory. A private constructor, an internal symbol, or an undocumented shortcut at host-setup sites is a finding.

- **Opaque host-type policy** — distinguish the facade the backend actually
  publishes:
  - For configurable or defaulted type bindings, the runner fills every
    separately named entry and may choose the same concrete host type or type
    constructor for multiple compatible Kio declarations. Exercise an
    override when defaults are part of the contract.
  - For fixed or erased mappings, there are no host-selected type entries to
    fill. Confirm that the runner follows the documented mapping; do not
    demand or synthesize configurable slots.
  In either case, treating a shared representation as a collision, or
  generating wrappers, brands, tags, defined types, `NewType`s, or markers
  solely to keep opaque host representations distinct, is a finding.

Detection: read each runner's driver template / record-builder strings and confirm the entrypoints; grep the runner bins for direct `Package` construction or `__kio_runtime` used at host-setup sites.

## 2. Host-boundary mangler parity (3-way + docs)

The single highest-value check: the name a host must spell for each `host fn` has to agree across **runner ↔ emitter ↔ spec** (and not be contradicted by docs). This is the check that catches a recurrence of the "lower-cased" drift.

- **Rust** — compare, literally, the transformation in all four:
  1. `rust_owner(module)` and the native method leaf in [`kio-test-runner-rust.rs`](../../../ci/infra/kio-test-runner-rs/src/bin/kio-test-runner-rust.rs).
  2. `rust_host_owner` and `render_rust_host_trait` in `kio-rs/src/backends/rust/emit.rs`.
  3. `specs/backends/rust.md` § Host record contract and § 2. Implement the host interface.
  4. `docs/hosts/rust.md` § 2. Implement the host trait.
- **JS** — compare:
  1. `runner_host_paths` in [`src/shared/js_exec.rs`](../../../ci/infra/kio-test-runner-rs/src/shared/js_exec.rs).
  2. The `ReturnNames` host allocation consumed by
     `render_prepared_js_host_factory_prelude` in `kio-rs/src/backends/js/emit.rs`.
     The flat `host_module_key` names an internal record owner.
  3. `specs/backends/js.md` § 2. Build the host record / § Host record contract.
  4. `docs/hosts/js.md` § 2. Build the host record.

- **Every other backend** — the same 4-way ladder: the runner-side name helper in [`src/shared/host_api.rs`](../../../ci/infra/kio-test-runner-rs/src/shared/host_api.rs), the emitter's mangler in `kio-rs/src/backends/<lang>/emit.rs`, `specs/backends/<lang>.md` § Host record contract / § Item naming, and `docs/hosts/<lang>.md`.

Apply the same four-way comparison to **native package naming**. Compare
the dependency name, import name, and entry path under defaults and ordinary
overrides. For native dependencies read from a public manifest, such as a
Go module path or a Cabal package name, verify that the runner uses exactly
the published metadata to populate the same dependency declaration a host
would write. Trace code names independently. Deriving host declarations
or fixtures from emitted files is an `audit-test-strategy` finding.

Compare the transform itself — case handling, source `_` versus module `/`,
path boundaries, the `__` join where used, and target escaping — not just the
worked-example output. The runner protocol must retain exact `(module, leaf)`
fields until this rendering step; reconstructing ownership with
`rsplit_once("__")` or another parse of an already-flattened host name is a
finding. **A prose rule that describes a transform the code does not perform
(or omits one it does) is a finding even when the output coincides on today's
legal inputs**, because it misleads a host author and rots silently. When the
output coincides only because of a constraint, state the constraint
(module/subdirectory/package segments are lowercase per
`specs/language.md` § Naming conventions, so a Rust "lower-cased" step would
be vacuous) — and still flag any description that claims a step the mangler
doesn't take. JS and TS preserve source module components as nested host
objects. They apply word casing to each component and allocate child module
and function properties together in the owning scope. For example, `foo/bar`
uses `host.foo.bar`, while `foo_bar` uses `host.fooBar`.

## 3. Package-surface navigation parity

The export paths the runner calls must match the published package-surface
namespacing.

- The runner reaches exports through the documented facade tree.
  Root-module selectors use the backend's documented root rendering (usually
  the source spelling, with a keyword/unspellable fallback); nested-module,
  newtype-handle, and value selectors use their documented renderings.
  For Java, check source-derived fields in each owning scope and nominal
  types under `Shapes`. A native client should exercise both introduction
  orders for a source holder that competes with structural support, and
  distinguish a surviving class from one withdrawn and reintroduced.
  Confirm each runner's navigation expressions follow its
  backend's rule for every protocol's export-set (the roundtrip protocols
  navigate to bespoke exports — check each).
- **Finding:** a navigation shape the spec doesn't document (reaching a
  private item; a flattening the spec doesn't promise; treating a
  value `child`, nested module `child`, and public newtype `Child` as one
  selector; or conflating any distinct selectors whose candidate host
  renderings collide under the host language's identifier equivalence). The JS
  runner probing a value `child` and nested module `child` is legitimate only
  when both probes use the two distinct selectors documented by the backend.

## 4. Host-body realism

The host-fn bodies the runner supplies must be ordinary host code — a plain trait-method body (Rust) / plain callable on the record (JS) — exactly as a host author writes "whatever backing logic it likes" (`specs/backends/rust.md` § 2. Implement the host interface).

- Synthesized canonical bodies and protocol-specific bodies are legitimate — a host's body is its own business. **Not** a finding.
- JS I/O delegating to native globals via the embedding engine. **Not** a finding.
- **Finding:** a body that only works through a non-published coupling — reading a package-internal symbol, depending on emit order, or installing the callable under a key the package's documented lookup would not read.
- For normal returns, check values against the declared host type, including
  Unit and every admitted type argument of a polymorphic value. A cast that fabricates the
  result for only the fixture's chosen specialization is not a valid host.
- Failure witnesses must use the host interface's actual failure mechanism and
  leave subsequent effects observable. A flag that suppresses later calls' output
  cannot prove unwinding. Separate positive coverage from failure coverage when
  that failure mechanism does not apply to a host interface; do not fabricate
  an exception or silently change the interface to fit the test.

## 5. Naming types in host signatures

Read a host callback or exported function signature as an external caller.
Use its documented source or contextual type name where one is provided. A
signature can also use an ordinary native type or a shared public type such as
Go’s `Product[T0, T1]`. Check that the runner can name that type from the
public contract alone, including its type arguments and declaration owner.

Flag a driver that guesses a private layout, reaches an internal path, or
reads the generated output to discover how to spell its signature. Compare
its call site with the backend’s host guide and the published type mapping.

When a public type or member spelling changes, find the independent drivers
that write it, including callback annotations, constructor calls and match
arms. Exercise each distinct spelling against an emitted package with the
native host tool. Where several packages use one protocol, check whether its
driver assumes a parameter name or type alias specific to one package. A
documented native or shared type can express the protocol in every package
when the Kio signatures differ only in those names.

## 6. Namespace parity and coexistence-driver realism

Check the native consumption and facade contract in
[`specs/backends/`](../../../specs/backends/). The runner resolves each
artifact's documented dependency coordinates, import names, and entry paths
from its own descriptor or public package-manager metadata as applicable.
Validate any fixed public member such as `create`
within the native scope that owns it. A default baked into the runner that
ignores an accepted target override is a finding.

- The **coexist driver** ([`ci/infra/kio-test-runner-rs/README.md`](../../../ci/infra/kio-test-runner-rs/README.md) § The coexist protocol) must host both packages the way a real host would: each instance created through its own published factory, each behind its own host, calls genuinely interleaved (first → second → first), no cross-instance state. This is the executable check of `specs/backends/README.md` § 4 Package isolation and § The package facade § Coexistence. A coexist arm that fakes the interleave — one instance reused, cached output replayed, the second package built but never instantiated — is a finding.

## 7. docs/hosts ⊆ {spec, runner} — contradiction, not omission

Walk every **concrete** integration claim in `docs/hosts/<lang>.md` — factory name, trait/record path, mangling rule, navigation shape, host-record nesting — and confirm each agrees with `specs/backends/<lang>.md` and the runner.

- A detail `docs/hosts/` *omits* is fine; the guide is a companion and may send the reader to the generated artifact or the spec.
- A claim `docs/hosts/` makes that *contradicts* the spec or the emitter is a finding. (The "lower-cased" mangling claim was exactly this class.)

## 8. Cross-check against independently authored emission hosts when needed

The fixed named runner protocol is the default public-interface oracle. When a
backend-specific public-host fact cannot naturally and independently be
expressed by that runner, compare the necessary
`test-data/emissions/<backend>/*/HOST_INTERFACE` host with the runner's
technique. The two are intentionally independent:

- the emission host is determined independently from the public backend spec:
  normally fixed checked-in source, or for mechanically-wide repetition a
  deterministic expansion of fixed checked-in parameters; neither form reads,
  copies, greps, patches, or parses generated files to discover how to call them;
- the runner synthesizes its host solely from a fixed named protocol, receives
  an output directory opaquely from a golden, and may compile/load the artifact
  in the ordinary documented way; and
- an `ARTIFACT_SHAPE` emission is irrelevant to host fidelity except when its
  durable spec fact is the public path or manifest the documented host must use.

A `HOST_INTERFACE` emission that merely repeats a contract already proved by a
fixed runner is a placement finding, not required redundancy.

The factory, host-record/trait, native naming, selector navigation, and
public type spellings used by both should agree with the backend spec without
sharing producer-derived metadata. Agreement proves two distinct things: the
protocol runner exercises cross-implementation runtime behavior, while the
fixed host independently exercises public integration and type relationships.
Neither result alone establishes the human-usability verdict owned by the
family audit. The emission is supplemental and never satisfies a runtime
backend-completeness cell. A runner that passes only because it uses a private shortcut, or a fixed
host that was adapted from generated output, is a finding.

## How to report

Group findings into:

1. **Entrypoint / host-binding divergence** — the runner stands the host up
   via a non-published constructor or internal reach, wrongly requires
   distinct concrete representations for opaque host types, or invents
   configurable entries for a fixed/erased facade (§ 1).
2. **Native naming divergence** — runner, emitter, spec, or guide disagree
   on a native dependency, import, entry path, or host-boundary name (§ 2).
3. **Navigation divergence** — the runner calls an export path the spec doesn't document (§ 3).
4. **Body / shape-naming coupling** — a host body or signature that only works via a non-published coupling (§ 4, § 5).
5. **Naming / coexistence divergence** — a default baked into a runner that
   ignores a configured name, or a coexist arm that fails to host two live
   instances (§ 6).
6. **docs/hosts contradiction** — a concrete `docs/hosts/` claim that contradicts the spec or emitter; omissions are not findings (§ 7).
7. **Fixed-host mismatch** — runner and independent `HOST_INTERFACE` evidence
   disagree on the public integration technique, or the emission host derives
   its interface from current output instead of the public spec (§ 8).

For each finding, cite the runner `file:line`, the emitter mangler / contract it should match, and the `specs/backends/` (and, where relevant, `docs/hosts/`) section.

**Default: report only.** If invoked with a fix-it directive, follow [`ai/topics/audit-fix-mode.md`](../../topics/audit-fix-mode.md).
