# Backend emitters

Trigger: investigating, discussing, implementing or reviewing backend behavior.

A backend emitter ("lowering") translates the post-typecheck IR into idiomatic source for one host language. This page is the map: where the emitters live, where emission sits in the pipeline, the runtime model a new emitter reproduces, and the disciplines that govern backend work. It does **not** restate the FFI contract — that's [`specs/backends/`](../../specs/backends/) — or the general kio-rs front-end — that's [`ai/topics/implementation.md`](implementation.md).

Numeric emission constructs the compiler's selected value; it does not parse
Kio source spelling or decide range and rounding policy. Follow
[Numeric literal values](implementation.md#numeric-literal-values), and verify
native construction preserves that value, including signed zero and conversions
through a wider intermediate type.

## Where the code lives

- [`kio-rs/src/backends/mod.rs`](../../kio-rs/src/backends/mod.rs) — the framework coordinator. Read its module docstring first: it defines the `Profile` descriptor (what the host language natively expresses — named records, sums-with-payload, pattern matching, GC, …), the `RuntimeSupport` convention (`None` vs `EmbeddedFile`), the **per-module `par_iter` fan-out** every `lower_package_*` entry point must follow (modules lower in parallel, concatenated in deterministic `BTreeMap`-order for byte-stable output), and the runtime-support-library convention.
- `kio-rs/src/backends/<lang>/` — one submodule per shipping backend (`js/`, `ts/`, `rust/`, `go/`, `swift/`, `haskell/`, `java/`, `python/`); the backend-neutral structural machinery they share sits beside them in [`skin.rs`](../../kio-rs/src/backends/skin.rs), [`product_rebuild.rs`](../../kio-rs/src/backends/product_rebuild.rs), [`reconstruct.rs`](../../kio-rs/src/backends/reconstruct.rs) (see § Runtime model), and [`namespace.rs`](../../kio-rs/src/backends/namespace.rs) (per-backend derivation and validation of host artifact names). Each backend ships a `profile()` plus `lower_*` entry points; two worked examples:
  - [`js/`](../../kio-rs/src/backends/js/) — `emit::lower_package_to_factory_module(&Package<Routed>, ns)` fans out per module, emitting a single ES module with a `create(host)` factory shared by the JS and TS targets. `RuntimeSupport::None`: dynamic typing makes every helper a one-liner the per-variant emit inlines.
  - [`rust/`](../../kio-rs/src/backends/rust/) — `emit::lower_package` / `lower_package_with_options(&Package<Routed>)` produces a `RustCrate` (file-name → content map). `runtime.rs` is the embedded `src/__kio_runtime.rs`; `thread_safety.rs` selects local or `Send + Sync` storage. Exercise both modes with cloned handles, escaped callbacks and reentrant calls. Check cross-thread use with `send_sync` and local mutable state with `local`. The body is **erased** behind opaque `KioStoredValue` tokens; the typed FFI skin consumes the prepared facade catalog to emit the sealed `KioType` marker algebra, exact nominal and application carriers, module-owned host traits with their aggregate, and marker-directed conversions in `emit.rs`. `RuntimeSupport::EmbeddedFile` owns the raw default `Rc<dyn Any>` operations and their thread-safe `Arc<dyn Any + Send + Sync>` transform; public facade code never performs an unchecked downcast.
- [`kio-rs/src/backends/kio_prime.rs`](../../kio-rs/src/backends/kio_prime.rs) — the Kio' backend (`kio build` selects it via `kio_prime::emit_module` / `emit_package_file`): rebuilds `Module<Prime>` as surface and pretty-prints. Not an FFI backend — its emitted `.kio` is what `ci/infra/kio-prime-check-rs` verifies.
- [`kio-rs/src/cmd/build.rs`](../../kio-rs/src/cmd/build.rs) — the build-side dispatcher that selects a target's lowering and writes its files (including the embedded runtime-support file) under the build target's output directory.

A new backend plugs in as a sibling submodule: a `profile()` plus the `lower_*` entry points, wired into the build dispatcher.

## Where emission sits — the Kio' boundary

Emitters run at the **tail** of the pipeline (see [`kio-rs/src/pass/mod.rs`](../../kio-rs/src/pass/mod.rs) for the full phase list). The full front-end checks `Lowered`, substitutes its completion records into Prime, validates the assembled package with the standalone Prime checker, and canonicalizes its statement spine. The Kio' front-end reaches the same validated, canonical Prime boundary directly. The shared backend-agnostic preparation for host emitters is:

- [`pass::structural_recovery`](../../kio-rs/src/pass/structural_recovery.rs) plus [`pass::optimize`](../../kio-rs/src/pass/optimize.rs) — `Prime → Enriched` and backend-neutral optimization: collapses right-leaning intrinsic chains into the n-ary `Expr::Enriched*` structural nodes (records / tuples / projections / sums / match / conditional), then optimizes that enriched package. The combined result is the enriched-cache boundary.
- [`pass::route`](../../kio-rs/src/pass/route.rs) — `Enriched → Routed`: classifies every call site into an `Expr::Low*` variant (host fn, module fn, qualified module fn, closure, the newtype constructor / projector variants; indirect-call, one-binder `LowTypeApplication`, `__absurd__`), with mangled names pre-resolved and type-args pre-split from value-args. A direct call's adjacent leading binders may remain on that call's `type_args`; a standalone or computed type elimination is one nested `LowTypeApplication` per binder. Neither shape may cross a value-application boundary.
- [`pass::capabilities`](../../kio-rs/src/pass/capabilities.rs) — annotates the `Routed` IR (escape / lifetime annotations the Rust backend consumes).

The Kio' emitter consumes validated, canonical `Prime` directly. A host emitter consumes `Routed`, whose computations came from that strict Kio' and have been structurally recovered, optimized, routed, and annotated. Consequences:

- Public names, signatures and generated documentation must also be reproducible
  from emitted Kio' and the same explicit package inputs, including signature
  history and target configuration. When lowering synthesizes a public
  declaration, preserve readable names on the declaration and its bound uses.
  Exercise the [textual round trip](../../TESTING.md#test-layers) on a case
  where lowering changes the declaration.
- The surface-form boundary holds before the IR ever reaches an emitter — imported block calls such as `if`/`else`, `scope`, `do`, and `match`, tuple literals, other macro forms, and UFCS are all gone before Prime. Saturated, directly recoverable structural roots become `Enriched*` nodes. Residual applications — including partially applied and type-only application stages — and indirect uses remain generic through structural recovery and follow ordinary `Low*` routing. `__absurd__` has no structural form and receives its dedicated `LowAbsurdCall` route. An emitter never sees, and must never reintroduce, a surface-only form. (The headline rule is AGENTS.md § Universal rules — "Surface forms must not survive into Kio'"; the front-end side is [`ai/topics/surface-forms.md`](surface-forms.md), guarded by [`audit-surface-forms-survival`](../skills/audit-surface-forms-survival/SKILL.md).)
- An emitter dispatches over the pre-classified `Expr::Low*` / `Expr::Enriched*` families rather than re-deriving call-site kinds or structural shape. Don't re-walk for shape the recovery passes already established.
- `FnDef` / `FnExpr` canonical `Signature` groups are the sole authority for
  abstraction order. Type groups introduce one abstraction stage per binder;
  value groups introduce the ordinary product-domain function stages. Routed
  elimination reads only the explicit `type_args` / `LowTypeApplication`
  nodes already present in its tree. Never reconstruct either side from
  declaration parameter spelling, callee provenance, an ABI arity, or a
  producer-side side channel.

## Callable purity and dispatch recovery

The [shared purity analysis](../../verification/lean/KioSurface/Optimization.md#when-evaluation-can-skip-an-operand)
distinguishes effect-free evaluation from a
value that cannot carry a host capability. Reading a path or constructing a
closure is effect-free even when invoking that value is unknown. An ordinary
validated `pure fn` can call its parameters, so its marker alone cannot prove
that `apply(host_callback)` is effect-free. Calls require a callable and
arguments proved capability-free; unknown values remain conservative. Literal
closures use their checked executable structure, with lexical binders tracked
separately from exact local, selective-import, and qualified-import function
declarations. Types and source arrow identity gain no purity classification.

Structural recovery consumes that proof for `__if_then_else__`, `__and__`,
`__or__`, and `__either__`: a proved-pure computed handler may be evaluated in its selected
branch or arm. Other computed handlers retain eager bindings in original
argument order, including a preceding computed condition or scrutinee. The
optimizer shares the analysis for let fusion and dead-code elimination.
`FnDef::purity` survives Prime, Enriched, and Routed; imported declaration facts
enter each consumer's enriched-cache key. Ordinary exact resolution and lexical
shadowing determine the facts, so unrelated added declarations cannot change
the meaning of an existing call.

For [Boolean control flow](../../verification/lean/KioSurface/Backend.md#boolean-control-flow),
account for evaluation of both factories and invocation of just the selected
thunk. Preserve the original carrier on the skipping path. Before using a
native operator, prove the representation and the retained operand agree
with the conditional. For literal folding, discharge the
[conversion obligations](../../specs/backends/README.md#literal-construction-and-truth-tests)
for the exact host type. Trace ordinary calls even when the literal
and its truth test disappear.

For sum dispatch, preserve the [verified staging order](../../verification/verus/either-tail-capture/argument.md#staging-the-three-operands)
when lowering the enclosing lets. Keep producer evaluation distinct from
the selected invocation.

This rule applies to these dispatch occurrences on JS, TypeScript, Python, Java,
Rust, Go, Swift, and Haskell: they consume the same recovered and optimized
artifact. The Kio' backend bypasses host preparation and retains the original
strict calls. The runtime workflows are
[`exec_pure_handler_factories`](../../test-data/goldens/00_success/exec_pure_handler_factories/)
and [`exec_handler_factory_order`](../../test-data/goldens/00_success/exec_handler_factory_order/).
Private firing, shadowing, callable-argument, and cache-equivalence guards live
beside the shared passes and enriched cache.

The [dispatch measurement record](../../evidence/backend-performance.md#callable-purity-dispatch-recovery)
retains the avoided-work counts and bounded compiler-cost evidence. Each
queried expression is visited once by the proof; declaration facts are indexed
per consumer module, without traversing callee bodies or solving a package-wide
effect graph.

### Native Boolean and branch recovery

`__and__` and `__or__` recover through the same `EnrichedConditional` used by
`__if_then_else__`. The left operand supplies the test and the skipped-branch
result, so stage a computed value once and reuse the exact carrier. Keep an
effectful right-thunk factory after that evaluation and before selection; only
invoking the obtained thunk is conditional. Inline nullary lambdas contribute
their bodies directly. Reuse tuple-slot propagation, let fusion and beta
reduction when macro expansion introduces an administrative product or let.
Recognition follows validated structure, including ordinary library NOT
expressed as a conditional, without a library-name or producer-identity hook.

Native operator syntax is a representation capability, not a language-family
property. The shared [Boolean classifier](../../kio-rs/src/backends/boolean.rs)
serves bodies with primitive Boolean representations: JS/TypeScript,
statement-free Go operands, and pure Haskell expressions. Statement-bearing Go
operands and effectful Haskell branches use native `if`; preserve Haskell's
strict operand staging. Rust and Swift retain their exact associated carriers
through native conditionals. Python and Java retain exact host objects, inspect
truth through their adapters, and execute the selected recovered child in their
existing runtimes. Their branch evaluation needs no Kio thunk object. An
expression-result wrapper required by a host emitter is distinct
from a delayed branch closure. Prime emission bypasses recovery and retains
the explicit intrinsic.

Pin wrapper removal through realistic nested macro/operator expansions as well
as direct intrinsic calls. Keep opaque callbacks as negative controls, and
exercise a custom carrier with payload beyond truth where the backend retains
one. Assert that payload independently of its truth equality. Pair native-form
and thunk-elimination firing checks with compile/runtime measurements at the
[backend evidence boundary](#backend-evidence-boundary); correct final values
alone cannot show that an avoidable closure disappeared. Runtime order and
single-invocation coverage includes
[`exec_boolean_operand_intrinsics`](../../test-data/goldens/00_success/exec_boolean_operand_intrinsics/).
The [Boolean recovery measurement](../../evidence/backend-performance.md#boolean-operand-recovery)
records the source comparison, closure counts, runtime profiles and claim limits.

## Runtime model — the body and the FFI skin

A backend splits into two zones. The **FFI skin** is the host's typed contract — host record, host-native structural presentations, exported signatures, the per-signature boundary wrappers; it stays fully typed and idiomatic (see [`specs/backends/README.md`](../../specs/backends/README.md)). The **internal body** is the computation that implements the package's functions — no host ever reads it, calls into the middle of it, or sees its types.

**The FFI skin is a human-facing API, not merely compiler output that happens
to type-check.** A host author must be able to discover, name, construct, pass,
and inspect boundary values through ordinary host-language tools and idioms,
using the backend spec and host guide rather than reading generated internals.
Correctness, collision freedom, and deterministic naming are necessary but do
not discharge usability: a package-wide flat bucket of unrelated nominal
types, opaque codec/hash names as the ordinary spelling, mandatory public
`Any`/`Object` casts on a statically typed host, or helper scaffolding that
hides the real facade from documentation are findings when the host has a
clearer native organization. Preserve Kio's package/module/declaration
ownership in the host's natural namespace/type mechanisms, keep readable names
primary and collision-proof fallbacks exceptional, and compile representative
host-authored call sites against the actual public facade. The owning audit is
[`audit-backend-family-conformance`](../skills/audit-backend-family-conformance/SKILL.md)
§ Human-usable host facade.

Start with the code a host programmer would want to write for a common task.
Compare it with the same task using the generated interface. If callers would
routinely write their own wrapper, consider putting that convenience directly
on the generated API. Keep additional steps when they serve a concrete purpose,
such as preserving a private constructor or passing a value through generic code.

Write the host side of one realistic callback, including its signature. Use
the supported static checker when the host API supplies types. Name a returned
value in a local annotation and pass it back into the package. This exposes
types that are easy to consume by inference but hard to spell, unnecessary
generic parameters and inaccessible names in the generated signature. Where
a host supplies generic storage, include direct use of a concrete application
and the corresponding generic path through the same storage.
Derive support for nested values from the complete public type before
deciding which outer aliases have names in the host. A type argument can
need an operation even if its enclosing type has no separate declaration.

When redesigning a host interface, identify which existing operations the
replacement supersedes. If the authorized compatibility policy permits
removal, retire the old entry points and the emitter, runner, fixtures and
documentation used solely for them. Carry forward their behavioral coverage
through the new public API. Keeping two paths requires a current contract or
a concrete host use that benefits from both. Check that use in the host
language, including visibility and generic calls where they matter.

### Review the delivered interface

Start with the dependency name and the task. Use the host's ordinary project
view, imports, public documentation and diagnostics. Show how someone finds
what to implement in application code, where to start calling the package
and how to use the result. Also try entering through a definition or an
error. Generated files, public helpers and examples should make those
decisions easier. For each confusing distinction, ask what the caller or
native tooling would lose if it disappeared. A file listed in a manifest
that Kio itself writes needs a reason beyond that listing.

Check the help a caller sees on an imported symbol. Use the host's native
documentation form for guidance on public declarations. Keep file notices
and implementation comments separate. When Kio generates the explanation,
say what the caller supplies, what they can do with the result or which
observable behavior matters. Repeating a type name explains none of these.
Use the actual public names and requirements for this package. Preserve
authored documentation and check that partial documentation cannot look
like a complete list of requirements. Check Kio's own directions from the
installed package. Preserve links in author text without visiting them.

Try the expression an experienced host programmer would write first.
Check its actual result, including plausible mistakes that compile. Vary
the example until the caller has to do something different. For example,
unpack three unnamed results, then use the same value in a callback or
generic container. Explain why an extra step belongs where callers pay
for it. A constraint on storage alone does not settle how to read a result.

Inspect diagnostics from a normal consuming build, including successful
library emission and the host's customary checks. Identify whether each
warning comes from the generated code, the client, a dependency or the
tools. Prefer removing its cause. Justify the scope of any suppression and
check that useful diagnostics still reach the caller. Follow the
[host-version rules](specs.md#host-version-support) before adopting a
compiler-specific workaround.

Use the [examples of host API ergonomics](../../evidence/host-api-ergonomics.md) to
find approaches worth comparing across languages. Update the page in the
same change when a caller's workflow, a stated limitation or a linked
example changes. Add a runnable client for a distinct approach or reuse
one that already demonstrates it. Say what the example establishes and
what it costs. Replace or remove obsolete claims. Keep the contracts in
the backend specifications.
Keep comments explaining an observable requirement or a rejected
representation with the executable example. Link to that code from
comparisons so readers can check the current example.

A short example can hide hundreds of public helpers generated for repeated uses of
the same type. When the list grows with signature size, compare a small
package with a representative generic one. Identify what each group lets
the caller do and whether one declaration-owned operation can serve several
uses. Check the distinctions that matter before sharing an operation, such
as visibility, type identity or which package instance supplies a conversion.

### Compare native representations

Before selecting or substantially revising a public value representation,
compare the host's relevant native alternatives through actual host code.
Use the shared [host-interface example portfolio](../../specs/backends/README.md#host-interface-example-portfolio)
and the corresponding independent host clients as concrete starting points.
Start with the ordinary authoring workflow: a row with meaningful source field
names should offer readable named construction and access, using the host's
idioms. A readable type alias over positional fields does not establish that
workflow. For products, compare named tuples where supported with records or
structs; for sums, consider native variants and pattern matching alongside
library carriers. Assess construction, field access, destructuring,
matching, naming and diagnostics as well as passing the value through generics,
callbacks and opaque host containers. Reuse representative evidence; an
exhaustive cross-product of examples is not required.

A private runtime protocol or converter that currently requires a wrapper is
an implementation constraint, not proof that the public wrapper is necessary.
Assess a bounded internal adaptation before rejecting a simpler native API.
Conversely, labels, flattening and aliases may affect native generic identity;
successful direct assignment alone does not prove substitution works inside an
opaque container. Keep necessary nominal access and recursion boundaries.
Use explicit typed views or conversions where appropriate, without assuming
every host needs a helper or the same representation.

Do not promote a convenient canonical carrier into the ordinary public API
merely because its generic substitution is easy to prove. Named access is part
of the row workflow, not an optional extra that can be omitted from the
recommendation. Show how the named API composes with generic boundaries; if an
opaque-container constraint prevents the proposed composition, present the
precise conflicting calls and viable named alternatives. Neither silently
weakening the semantic contract nor replacing named fields with positional
access settles that design question. Existing public contracts retain their
approval requirements.

Record the native alternatives considered, the complete host workflow used
to compare them, and the reason for the selected representation in the existing
backend decision evidence. A recommendation based only on the current emitter
or a general claim of idiomatic output is insufficient. Apply this comparison
to analogous capabilities in other backends, recording justified differences.

### Source names and interoperability

Use meaningful source names actually used at the public boundary. Reuse a
suitable existing nominal or host type directly: `foo(arg: A)` needs no extra
argument alias or wrapper. Preserve a useful written alias such as `PrettyType`.
For an anonymous shape that needs a name, derive one from its function and
parameter or result context. Named parameters can produce names such as
`BarAbc` and `BarXyz`; unnamed parameters can use positional names such as
`BarArg1` and `BarArg2`, following the backend's documented conventions. Do not
replace an anonymous boundary's contextual name with an unrelated source alias
merely because their expanded types are equal. Avoid names mechanically
assembled from all component types when the source context provides a clearer
name.

Use a meaningful source label in a callback helper when the backend exposes
named parameters. For example, the specialized function for `relay`'s `value`
parameter can be `relay::ValueFn`. In positional APIs, the argument number or
application stage can identify exactly what the caller supplied. Follow the
same label-eligibility rule across equivalent interfaces, including intentionally
unnamed parameters. Keep internal traversal paths out of public names.
Inspect parameter hints in the generated declarations as well as the calls.
When two arguments share a host type, their names may be the caller's only
way to distinguish them.

Equal structural types can serve different roles. Judge per host whether to
emit separate native declarations with explicit conversions, equivalent
structural declarations, or aliases over shared storage. Readable declarations
may justify code duplication and the loss of automatic native assignability.
Do not arbitrarily make one public name the authoritative type and other peer
names aliases to it. A neutral implementation type with peer public aliases
can avoid that hierarchy, but check whether its artificial name dominates
diagnostics, completion or generated documentation. Share implementation where
it helps without making the host author reason about an artificial type name.

When a host can publish an inferred result, build a small library that
returns one and consume its published interface from a separate client.
Check the names that the compiler and documentation tools actually expose.
A type can have a public name while its constructor stays private. Check
that declared value exports exist at runtime and that private operations
are inaccessible through every public path.

Small interoperability helpers can make these choices easier to use: native
conversion traits or type classes, checked casts between equivalent views,
typed tuple decomposition and reconstruction, and `toEither`/`fromEither`-style
conversions to or from the host's ordinary binary sum representation.
Choose the host's idioms and demonstrate complete construction, access and
matching examples before adding helpers. A helper should remove real friction;
avoid redundant conversions where values already have the desired native type.
Generate safe conversions from checked semantic relationships, preserving
component and alternative positions, generic relationships, access restrictions
and evaluation behavior. Type-safe conversion between two views does not imply
conversion between arbitrary opaque containers of those views. Do not inspect
or map such a container without its declared operation, or claim that a useful
direct conversion alone establishes the complete generic interface.

Extend the shared checked boundary planning for reusable decisions and their
inputs: semantic shapes, source and contextual ownership, visibility,
conversion eligibility, and preferred names. Keep signature-history replay and
collision allocation shared, with native scope and name-equivalence adapters.
Each backend realizes those decisions using its language's useful records,
aliases, variants, generics and conversion mechanisms. Classify reusable
representation choices by demonstrated capabilities; shared planning should
support the distinct native workflows rather than impose one public layout.

Choose these preferred names before applying the shared
[public-name allocation](../../specs/backends/README.md#public-name-allocation)
policy. Signature history resolves actual collisions under the host's native
namespace rules, including conflicts between source declarations and generated
argument types. Do not require encoded kind prefixes or extra namespace layers
merely to prevent hypothetical cross-kind collisions. Use namespaces when they
help people navigate the API or express a real native boundary.

Start by writing the interface a host developer would choose. Use the
host's modules, packages, nested declarations, associated types and
receiver methods where they give an operation a natural owner. For
example, when a host can write `contacts.find(key)`, the method need
not repeat the module name. Check what the host can nest for each role.
A receiver may own methods even where the language requires a type
alias at package level. In a flat namespace, try the same ordinary
operations in several modules. If a family would routinely turn into
`Read`, `Read_`, `Read__` and so on, look for a meaningful distinction
such as `FileRead` and `SocketRead`. Use as much context as a reader
needs. Leave occasional clashes to the existing allocator.

Think about how a host programmer would construct, pass and reuse
each value. Would someone naturally pass the same object to two
methods? The answer depends on the language and the role of the
object. A Java argument class might take its name from one method,
such as `SelectArguments`. A Go helper working with several functions
might benefit from a shared row named after its cases. Choose what
reads naturally in that host, respecting any promised interchangeability.
The same question applies to results, callbacks and their support types.

Consider the next signature too. A type that appears specific to one
method today might later be used by several, or vice versa. Base its
identity on what it represents. Counting today's uses makes that
decision unstable. Replay sealed names and compile the earlier client
unchanged after adding or removing a use. When a shared type acquires
a better name, a native alias can preserve a promised spelling if it
preserves type identity and the operations clients use. Keeping the
sealed name can be simpler.

Ask callers for the choices only they can make. Take advantage of
type inference and information already available on the receiver.
For instance, choosing a payload type once should usually suffice
even when many slots use it. Check that the host can infer the types
in the actual call, including chains of method calls.

When asking for a decision, start with the general rule, its scope
and what the caller gains or loses. Show the alternatives in the
host language and point out the difference that matters, including
where any type choices come from. Identify other backends with the
same problem and explain any differences in their solutions.

Exercise the point where a native limit changes how the host makes
the call. Write out the resulting declaration and the caller's code
on both sides of the limit, including factories and any explicit
type arguments. Review the expanded code even when a runner generates
it. A short loop in a driver can hide hundreds of repeated choices.

Check how the first spelling reaches the allocator. Where an escape
can also be a literal sibling's preferred name, reserve the unavailable
key and submit the preferred name. Let the allocator choose a fallback
after it has considered every new preferred name. Compute the expected
owner of each spelling independently for every scope that uses this
rule, including fields, module holders and nested types. Repeat with
each owner introduced first in sealed history.

A generated type can take its name from fields or cases unrelated to
the function that exposes it. Use resolved shapes when replaying name
claims. Check a shape used by two functions, a shape exposed only by
a type declaration and a later source name that competes with each.
Check the generic spelling with independently chosen payload types,
including types the package itself never uses.

For a keyword, an inherited member or a collision, try the host's
ordinary escape or the backend's existing disambiguation rule. Do not prepend a generic tool or item label, expose
an encoded lookup key or join a declaration's entire path to avoid a
collision. Keep private identities separate from the names people type.
For independently derived paths, show that each segment remains distinct
and readable when a sibling has the escaped spelling. Check the same
examples at the next sealed version.

Include inherited members in native lookup. Determine whether signatures
compete using the host's actual parameter grouping, erasure and overload
rules. Share the decision across the applicable roles and the history
reader. For example, [Java exports and providers](../../verification/lean/KioSurface/Backend.md#inherited-java-methods)
both live on classes that inherit from `Object`. Use the same signature
test and fallback rules for both. Keep the runtime key tied to the
source declaration when the Java method needs a different name.

Carry each reference's owner through emission. A declaration and its uses
read the spelling allocated for the same identity. When generating imports
or splitting output across files, derive dependencies and qualifications from
those references while their owners are known. A native library member, a
generated declaration, and text in a user's documentation can all contain the
same word. Preserve that distinction even when a native API takes a
declaration's name as a string.

Report material host-usability defects regardless of `Host API stability`.
That field controls compatibility decisions, not quality assessment or
permission to suppress a finding. Distinguish source-confirmed interface
burdens, executed host evidence and proposed alternatives; current emitter
layout and successful runner execution are not semantic justifications.

Exploit expressive host capabilities to simplify the public API. Where native
higher-kinded parameters, polymorphic functions, algebraic types, or module
systems express the required relationship directly, prefer those idioms over
making the host author reproduce an encoding. Judge the resulting call sites,
not a language's reputation for expressive power: retain necessary ownership,
effect and staging guarantees, and justify remaining wrappers from those
requirements. Successful type-checking alone does not justify public ceremony.
Apply the [native generic identity contract](../../specs/backends/README.md#generic-substitution-and-opaque-constructors)
with ordinary host-created values and closures, including admitted structural,
nominal and opaque-application inputs. Compare the complete public scheme with
the host's native capabilities; an inference failure in the current marker
encoding does not establish a host-language limitation. Keep this consistent
with the [Kio-to-Kio identity check](#kio-to-kio-identity-check).
Reuse the [source declaration census](../../kio-rs/src/backends/name_candidates.rs)
and the [public name allocator](../../kio-rs/src/backends/public_names.rs).
They identify candidates and combine changes from the same sealed version
before allocating names. When using the [shared casing proof](../../verification/lean/KioSurface/BackendSpelling.lean),
establish that each input follows the source naming rules. If some names
need escaping, prove that a direct name cannot occupy an escaped key.
Check any additional transformation under the host's own lookup rules.
Backend planners supply the native namespace,
identifier equivalence, legal fallbacks and limits. For a bounded component,
establish how many distinct legal keys the allocator can try after native
normalization. Account for the parent, suffixes and any helper files before
applying the [ordinal proof](../../verification/lean/KioSurface/BackendBounded.lean).
For compact names, justify the inverse after host normalization. Count
reserved keys and overlaps with earlier spellings only once. Show that
the sequence remains reachable with machine-sized counters.
Pass the checked signature
history from the build. Native overload sets are not independent
namespaces: do not introduce overload resolution that can redirect an existing
host call when a distinct Kio declaration is added. Include past collisions and
fallback-name chains; a surviving name must not change merely because its former
competitor disappears. Supply the active owners, changes to legal keys
and same-generation reintroductions required by the [history proof](../../verification/lean/KioSurface/BackendHistory.lean).
Justify the supply of distinct legal keys at each generation. Count an
owner once, including when its old key is lost and it needs a fresh one.
Reconcile assignments and failures with the entire active inventory.
Check each visible owner against the same published declarations and bodies.
Check each sealed boundary and the provisional inventory against a client.
Show why its references still resolve when unrelated keys change owners.
For a retained assignment, follow the saved key to the published type
and the current body as in `Delivery.recorded`.
Reuse validated history instead of repeating signature
typechecking for naming. Evidence must distinguish an algorithm model from an
integrated backend and measured compilation cost.

Shorten a source-derived public identifier or module path only when a genuine
documented language, compiler or output constraint requires it. A cosmetic
readability threshold is not such a constraint. Share constraint handling;
record each backend's actual limit, encoding and generated filename/path
overhead. Respect explicit native names. Environment-dependent path
failures must not silently change the public API between machines. Keep public
spellings separate from exact semantic identities and private generated names;
neither a hash nor a per-artifact collision check alone proves cross-artifact
identity safety.

Roles govern whether a literal is admitted and which literal capability it
uses; they never substitute a production host type. Runner fixtures may map an
exact host-type descriptor to a private representation key, but that key is
not the source annotation's type name and must not be derived from a role, a
leaf name, or the final segment of a qualified identity. Backend evidence must
keep same-leaf declarations from different modules distinct and exercise a
non-default exact host binding where the backend supports one; an enforced
backend default instead cites the comparable-language override evidence.

### Proportionate naming limits

Distinguish ordinary source that generates excessive names from deliberately
enormous supplied names reaching native limits. Diagnose generator amplification
and reuse existing bounded-name mechanisms where applicable. An extreme-input
failure alone does not justify new public options, identity registries, or
elaborate fallback schemes. Establish the actual limit, realistic impact, and
simplest contract-compatible response before expanding machinery. Keep failures
clear and preserve collision safety; proportionality does not authorize silent
truncation, identity merging, or an unapproved restriction on accepted inputs.
Boundary tests remain useful without becoming requirements to support unlimited
names. Where the existing contract is stronger, surface that conflict rather
than silently weakening it.

When a public name exceeds a native limit, first try shortening the
offending component within its existing owner. Keep the result recognizable.
Check the shortened spelling in the same native namespace as any other
candidate, including against names already allocated in signature history.
Change another component or move a declaration only when the actual
constraint requires it. A potential collision alone does not justify an
empty public namespace.

### Optional static typing and runtime erasure

Support an optional host type system by default, through its ordinary
annotations, generated stubs, or typed companion, without requiring host
authors to adopt a fully typed style. User experience comes first: use good
judgment about the host's idioms and development culture, including where
dynamic typing is an ordinary choice. Judge actual dynamically written and
statically checked host code: ordinary calls, generic callbacks, and composition
of independently generated packages. Keep generated typing plumbing automatic
and expose readable public names; do not make ordinary host authors manage
encoded schemas or elaborate scaffolding merely to satisfy the checker.

Implementation difficulty alone never justifies a weaker or less usable host
interface. Prefer more backend work when it produces a cleaner, safer host API;
distinguish generated implementation complexity from user burden. Where the
host cannot express a relationship cleanly, a narrow, justified cast, erasure,
or diagnostic suppression can be preferable to elaborate host-side ceremony.
Assess that trade-off from concrete host examples, correctness and cost, not
emitter convenience. Explain what the checker proves and what the host or
generated implementation must uphold; test both valid and invalid uses, and do
not advertise unchecked relationships as checked. Existing contract guarantees
still apply: present any conflict and its alternatives rather than silently
weakening them.

For a type-erased dynamic runtime, verify
[type erasure at the FFI](../../specs/backends/README.md#2-type-erasure-at-the-ffi)
by tracing emitted direct and escaped/computed generic calls: generic actual
types are not passed as runtime values or inferred from opaque payloads to
satisfy the static skin. Nullary computation stages still preserve effects.
Compiler-prepared representation descriptors and nominal seals are not
generic-argument reification; retained type syntax alone does not prove a
violation. Inspect what the runtime consumes, not just what the artifact stores.

### Conversion placement and cost

Classify each conversion by the value's direction, not who initiated the call.
A host call into Kio has incoming arguments and outgoing results; a Kio call
into the host reverses those roles. Function-valued arguments and results carry
their own argument/result obligations when invoked later. Apply the universal
[shared-data rule](../../specs/backends/README.md#10-shared-data-stays-unchanged):
Kio data stays unchanged, and reading its fields has no effects. Do not add
defensive snapshots or mutation/provenance tracking merely to accommodate host
code violating that rule. Opaque host state and explicit host operations remain
separate; a mutable host box does not make a contained Kio tuple mutable.
Apply the common [host-value responsibility](../../specs/backends/README.md#11-host-values-satisfy-their-declared-types):
hosts supply correctly typed values. Keep ordinary output free of general
validators, observation stacks, extra call wrappers and check metadata. Keep conversions needed by valid
programs, native casts and authorized opaque-payload access; generic erasure
does not make those operations unnecessary. The public guarantees and
host-author obligations belong in the
backend spec and matching host guide, per
[the backend-spec requirements](specs.md#what-goes-into-a-backend-spec).

For [checked host calls](../../specs/backends/README.md#checked-host-calls)
trace the same prepared sites, grouping and nominal visibility as the ordinary
facade. Cover JS and TS together and Python at its actual conversions. Preserve
receivers, callback stages and exceptions across instances and independent
module loads. Check nested aliases on return and same-instance re-entry.
For each checked backend derive the native arguments from the same
partition as the [domain proof](../../verification/lean/KioSurface/BackendDomains.lean).
Account for implicit unit separately from an explicit unit argument.
For runtime checks keyed by call site, prove that lookup after installing
all sites returns the intended checks. Exercise repeated names across
modules and owners through the emitted interface.
Check that the [forwarding and observation proofs](../../verification/lean/KioSurface/Backend.md#where-the-check-runs)
apply to each callback and type stage. Exercise a return crossing two
distinct operations. Make an invalid result identify the inner operation
first. Include a second visit to the same instance after visiting another.
When a wrapper copies an aggregate, account for [both sets of fields](../../verification/lean/KioSurface/Backend.md#fields-of-an-argument-containing-callbacks).
Exercise mutations through the original and the argument passed on.
Release observations on unwind and leave opaque storage alone. Cover both
output modes and direct versus emitted Kio′.
Keep a [paired host case](../../test-data/emissions/README.md#host_interface)
for each supporting backend. Extend it for new ways of representing a crossing.
Compare an off → on → off rebuild with an unchanged ordinary build.

When reorganizing host capabilities, trace lookup as well as invocation.
Recording a provider once and rereading it on each call can observe different
callbacks, adapters and effects. Compare the existing contract, actual lookup
behavior and proposed host workflow; do not describe capture as a naming-only
change. State any capture order relative to other providers and initializers.
When a native method uses its receiver, acquiring it also establishes which
object its body will observe. Exercise a stateful method on two independently
created packages; a standalone function cannot reveal a lost receiver.
The shared-data rule for Kio values does not make arbitrary host capability
objects immutable or their getters pure.

Trace concrete views recovered after generic specialization or opaque storage,
including values that escape again before invocation. Do not inspect an opaque
container to invent a conversion. Compare a direct use with an equivalent use
through an ordinary Kio helper: an incidental helper wrapper must not be the
only thing enforcing a required host-crossing guarantee. Conversely, removing
that wrapper is unsafe until its load-bearing obligations are preserved.

Distinguish required conversion from conservative placement on internal calls.
For each proposed removal, identify its actual representation or access
obligation and establish why it is unnecessary or enforced elsewhere,
preserving host effects, callable stages and stack safety.
Measure metadata preparation separately from per-value traversals, copies and
callable dispatch: a warm plan cache does not make those costs disappear.
Diagnostic runs that disable conversions or access checks can attribute cost,
but an unchanged benign result does not establish semantic safety. Prefer
shared semantic planning; host representations may require different concrete
conversions without changing the shared-data rule.

Immutability does not establish that an invocation is effect-free. Reuse
[shared callable-purity analysis](#callable-purity-and-dispatch-recovery) when
an optimization depends on no intervening host calls, accounting for supplied
callbacks and any host code invoked by boundary operations. Neither that proof
nor the shared-data rule validates a nominal input, removes an actual callable
stage, or permits skipping a required effectful host conversion or adapter call.
A declaration's `pure`
marker is not a blanket conversion exemption.

### Strict evaluation on lazy targets

Apply the shared [evaluation-order contract](../../specs/backends/README.md#9-call-by-value-evaluation-order)
to the computation as well as its effect trace. For a lazy host or an emitted
lazy representation, trace demand through callees and arguments, bindings,
products and selected sum payloads, branch selection, closures, executing type
stages, and both directions of facade conversion. An action's completion or
forcing an outer constructor does not establish that its Kio-valued fields
have been evaluated. A declaration's `pure` marker alone is not an effect proof.

Distinguish an effect-order violation, a lawful optimization of total pure
work, and unnecessary retention of inputs by deferred computation. Correct
final values and ordered effects alone do not rule out the last. Conversely,
eliminating unused pure work is not itself a strictness defect. Follow known
Kio structure, not arbitrary host storage: do not recursively force opaque host
payloads, execute function bodies when constructing their values, or introduce
runtime type validation as a strictness repair.

Reuse comparable retained evidence while its source, representation, profile
and workload assumptions hold. Otherwise obtain bounded evidence at the affected
demand boundary. Supply valid, already
evaluated inputs; release the host's own input roots; compare a control with
the same preparation. Where collection statistics are available, inspect live
retention while the result remains reachable, then after demanding its fields
and dropping it. Peak process memory alone cannot attribute retention. Check
the ordinary supported build profile as well as relevant optimized output;
optimization hiding a defect does not repair the ordinary path. Record what
was source-traced versus executed. Keep resource measurements separate from
deterministic regression assertions; no exact cross-backend memory identity or
automatic whole-corpus memory campaign is implied. Reuse shared semantic facts
and check peers by their actual evaluation mechanism, not their family label.

### Generated call depth

Review host-stack growth beyond explicit recursion: ordinary binding and
expression sequences, immediately invoked closures, adapters and
macro-generated continuations can also accumulate frames. Distinguish
calls required by the program from calls introduced only to express a binding,
sequence or representation change. Prefer native statements or iterative
interpreter traversal for a straight-line body spine, preserving initializer
scope, captures, shadowing and effect order; do not flatten across arbitrary
function boundaries.

Use bounded execution witnesses plus a causal guard at the owning layer.
Record the actual runtime and stack configuration; a larger stack limit or a
different runner does not repair unnecessary frame growth. A passing fixed
depth is evidence for that workload, not proof of arbitrary-depth safety.
Check applicable backend peers and reuse shared lowering or rendering when
their semantic requirements agree.

Higher-order sequencing needs a separate argument: an ordinary bind function
may invoke its continuation zero, one or multiple times, retain it, or perform
effects after it returns. A surface macro name supplies no optimization
authority. Establish the relevant call/use facts before reducing its call
depth; uncertain cases remain unchanged. This is not a blanket tail-call or
constant-stack guarantee for arbitrary function composition.

### Backend proof obligations

For each backend, maintain the [argument and emitter map](../../verification/lean/KioSurface/Backend.md)
with the [proof index](../../PROOFS.md). A new backend or changed code path
must identify the applicable guarantees, production entry points, premises
and evidence. Trace the full path to the host, including source-only
packaging, generated declarations, runtime support and optional checks.
A reused proof needs a written argument that the current emitter establishes
its premises. Record open claims and their consequences.

Check coverage in both directions. For a new backend or mode, work
through each obligation below. For a new or changed proof, find every
production path that relies on the property, including other backends
and modes. Group paths only when the same argument establishes the
premises for all of them. Explain exclusions by the operation the host
performs. A shared theorem can cover several emitters, but each must
establish its assumptions.

In an automated comparison, derive the expected hosts from the
compiler and account for modes that change the operation. Compare
the identities observed for each example, including multiplicity.
Test that omitting a mode or repeating a different one in its place
fails, even if the total number of observations is unchanged.

- **Generation and names.** Give a written construction argument from an
  admitted package to legal files and scopes. Trace a declaration and each
  kind of use to the same resolved identity. Include native normalization,
  support names, fallback exhaustion and history replay. Require a machine
  proof for the invariant behind a new allocation or replay algorithm.
  Prove [candidate supply](../../verification/lean/KioSurface/Backend.md#choosing-a-name-and-proving-there-is-room)
  after native normalization, including truncation and limits on ordinals.
  For bounded names, account for the caller's handling of exhaustion.
  Show how the [reference proof](../../verification/lean/KioSurface/Backend.md#recovering-bindings-at-the-use-site)
  applies at each use, from the outer qualifier to the selected member.
  Account for nearest binders, separate namespaces and local freshness.
  For [hidden payloads](../../verification/lean/KioSurface/Backend.md#calling-the-continuation-of-a-hidden-payload)
  justify direct calls against opening the packet. Account separately for
  the public arguments, hidden witnesses, result type and payload ABI.
  Derive the hidden stages from the instantiated declaration. Exercise
  inferred and explicit witnesses in a payload that repeats one of them
  and uses them out of declaration order.
  Keep the enclosing computation in the comparison. Follow a reply
  through the caller's next effect.
  Account for [publication](../../verification/lean/KioSurface/Backend.md#from-the-package-entry-point-to-a-call)
  of both declarations and bodies. Show how a public client reaches each
  file and exercise a broken export with the same underlying code.
  Trace each [local binding](../../verification/lean/KioSurface/Backend.md#from-a-shadowed-source-name-to-a-native-reference)
  through both its initializer and a closure. Use different values of
  the same type so a wrong owner also fails on statically typed hosts.
  Exercise a collision and a later addition with an unchanged host client.
  For shared spellings, show that the [overlap test](../../verification/lean/KioSurface/Backend.md#names-and-references)
  covers all declarations applicable at each use site. Include a later
  declaration that competes with only one of several existing owners.
  For receiver constraints, prove that applicable declarations compete
  using the paths emitted for both the type and the value. Follow the
  [Swift argument](../../verification/lean/KioSurface/Backend.md#when-two-swift-getters-can-apply)
  when a projection can traverse several fields at once.
- **Evaluation.** Map callee, execution groups, operands, results and
  exceptional exits to the host's evaluation rules. Use a machine proof
  for changes to ordering or staging that go beyond the shared call
  argument. Relate each [execution group](../../verification/lean/KioSurface/BackendStages.lean)
  to the actual invocation, including type stages with no value operands.
  Check a returned closure and a unit expression with effects. Observe
  the full host trace in an independent runner.
- **Optimizations.** Show both when the intended construct is emitted and
  why it implements the original operations. Require a machine proof for
  recursive rewrites, binding or effect reordering. A local rendering step
  can use a written case analysis. Check an eligible and an ineligible
  example. A correct result alone cannot show the optimization fired.
  For [recovered intrinsics](../../verification/lean/KioSurface/Backend.md#recognizing-the-arguments),
  preserve the last operand's entire type after unpacking. Show that
  a computed argument still runs exactly once before dispatch.
  When removing a continuation, identify the binder consumed by its
  scrutinee. Prove that a nested scan gives the same capture answer
  as a fresh scan, including after further shadowing.
  For lookup by a serialized identity, prove the component boundaries
  survive encoding. Check that references use the declaration's key
  and reach its own representation even when modules share leaf names.
  Show why the generated body is well formed before arguing about
  execution. Account for every binding, argument and result, including
  dormant closures. Resolve calls against the delivered files.
  For calls between generated bodies, show how each invocation enters
  the selected body with its actual type arguments and value slots.
  Derive agreement for nested calls without assuming it for the callee.
  For requirements inherited through calls, specify which children
  contribute facts now and which contribute them under a closure. Prove
  propagation through chains and cycles independently of traversal order.
  For recovered sums, also exercise a chain that can flatten only partway.
  [Check the stopping point](../../verification/lean/KioSurface/Backend.md#recovering-and-emitting-a-match)
  and the remaining payload type. For a static arm lookup, connect the
  actual scrutinee, index and recovered arity to the [slot proof](../../verification/verus/either-tail-capture/README.md#recovering-the-payload-type-at-the-emitter)
  or verify the alternative lookup. Trace every branch, including both
  factory calls in the retained suffix and their absence on earlier arms.
  At each stop show that selection stops reading tags before inspecting
  the continuation's argument. Exercise a later factory that observes
  the whole remaining sum before another dispatch.
  Connect the actual renderer to the [selection proof](../../verification/lean/KioSurface/Backend.md#checking-the-rendered-branches).
  Cover the enclosing syntax or serialized operation, the environment
  used to emit each body and the treatment of the terminal payload.
  Challenge the evidence with a change to the generated dispatch that
  preserves the returned value but changes the selected call.
  Follow each public callback argument into the dispatch. Reject an
  adapter that forwards another callback of the same type, even when
  the entire inner match is correct. Establish that the wrapper
  actually returns the result of that match. A correct expression
  can be present in the output and never run. In a mutable language
  account for intervening assignments, including those to parameters.
  For [product selection](../../verification/lean/KioSurface/Backend.md#projecting-a-product),
  connect type lookup and value access at the same declared width. Show
  why a computed target runs once and a final product stays intact.
- **Declarations.** Relate each host type to its executable representation,
  through erased calls, casts, adapters and public newtype capabilities.
  Use a written derivation for a direct native mapping and a machine proof
  for a new general rule about erased or polymorphic values. Check the
  implementation separately from acceptance of its declaration.
  Include the backend in the [projection comparison](../../verification/lean/KioSurface/Backend.md#reading-a-declaration-and-its-implementation).
  Read the chosen slot, leading type applications and any public type
  from generated artifacts. Connect acceptance to the source argument's
  position and value at every valid specialization.
  Exercise applications where the type and value arguments differ in order.
  For runtime type checks, follow the type stored at construction and
  the type recovered at invocation. Relate both to the declared type.
  Include the witnesses used to pack arguments. A successful host build
  alone cannot rule out a failed downcast on the first call.
  When [partitioning claims](../../verification/lean/KioSurface/Backend.md#partitioning-the-allocation-history),
  show every competing fallback stays in its preferred group. Include
  shortened names and historical owners in the argument.
  Where calls use [shared plan indices](../../verification/lean/KioSurface/Backend.md#looking-up-a-generic-stage-in-java),
  prove that storage identity determines every runtime projection.
  Check collisions and follow each key from preparation to execution.
  For [effectful exports](../../verification/lean/KioSurface/Backend.md#declared-results-of-effectful-calls)
  index the argument and result relations by their types. Justify each
  conversion on the corresponding relation and follow the failure path.
  Prove [lookup by owner](../../verification/lean/KioSurface/Backend.md#joining-a-public-name-to-a-body)
  independently of declaration order. Follow public properties through
  wrappers to the bindings visible at each call. Account for later writes
  and shadowing. Exercise different return bindings with a single type
  parameter shared by every argument and the result.
  Trace [erased values](../../verification/lean/KioSurface/Backend.md#checking-an-untyped-implementation)
  from each argument position to its binding, through substitution and
  back through result conversion. Establish the inverse on each encoder's
  image. For function results establish the relation on subsequent calls.
  Show how the [host request and reply](../../verification/lean/KioSurface/Backend.md#resuming-a-generic-body)
  correspond to the current call, including visible type applications,
  the retained continuation and its result type after each reply.
  For [first-class type stages](../../verification/lean/KioSurface/Backend.md#keeping-the-same-generic-carrier),
  show why instantiating an outer variable preserves the carrier.
  Trace the scope, kind and position of each capture from definition
  to use, including two positions with the same actual type.
  When a backend [closes inner stages first](../../verification/lean/KioSurface/Backend.md#closing-a-rust-callback-one-binder-at-a-time),
  prove that the inner descriptor exposes exactly the variables the
  enclosing stage needs. Reconstruct its result from the actual arguments
  and compare it with an independent reading of the input type.
  Map the [argument slots](../../verification/lean/KioSurface/Backend.md#how-the-argument-slots-reach-the-body)
  to each emitted binder in both directions. Show where the last binder
  takes a whole product and where a unit is supplied. Check the slot
  boundaries before and after substituting a product or unit.
  Include a control that changes the body while keeping the declaration.
  Follow each type application from the public method to the value call.
  Account for stages consumed by a named method and stages returned as
  closures. Check that an older intermediate cannot supply the callee.
  For an interpreter, follow the stored program through decoding and
  factory construction to the instance. Check that the code inspected
  is the code the interpreter receives.
- **Composing a body.** Map every [routed form](../../verification/lean/KioSurface/Backend.md#composing-an-expression-body)
  to the control operations and prove the local value, heap and event
  relations. Extend the induction for a new control form. Keep the
  interpreter and native dispatch checks aligned with the production paths.
  Account for separate dispatches independently, including a backend's
  pure and effectful routes. Explain which forms can reach each route.
  Read [dispatch in delivered files](../../verification/lean/KioSurface/Backend.md#from-nested-calls-to-delivered-dispatch)
  through the call and its result. Distinguish same-typed callbacks by
  position and check that changing their order changes the decoded calls.
- **Returned functions.** Justify [later invocations](../../verification/lean/KioSurface/Backend.md#using-a-function-returned-by-a-package)
  from the published type, the call instruction and the implementation
  of capture. Check repeated use after another closure changes host state.
- **Delivered files.** Establish [destination separation](../../verification/lean/KioSurface/Backend.md#delivering-the-emitted-package)
  for the full package, including generated support and native metadata.
  Compare every byte through the API, disk and a confirmed artifact hit.
- **Numeric tokens.** Trace the [checked value](../../verification/lean/KioSurface/Backend.md#carrying-a-numeric-value-into-a-host)
  through the actual carrier. Account for integer width, a single
  rounding decision, subnormal values and the sign of zero.
- **String tokens.** Check [scalar preservation](../../verification/lean/KioSurface/Backend.md#preserving-string-values)
  in the host lexer, including escape termination and source characters
  that can invalidate a token. Extend the exhaustive reader check for
  each new renderer. Check any chunking before and after serialization.
- **Loop transfers.** Preserve the [turn boundary](../../verification/lean/KioSurface/Backend.md#returning-control-to-the-loop).
  Prove that a saved continuation schedules its resumption and the
  current call returns to the driver. Separate driver reuse from an
  invocation during a synchronous host wait. Recheck both on the host.
- **Packages and callbacks.** Show how a caller obtains the receiver.
  For per-instance state, even with an empty host, check simple creation
  and disposal. Trace each distinct way an exported receiver or callback
  keeps state alive. Retain it after dropping the package variable and
  exercise a call that depends on the original instance. Check that the
  same state can be reclaimed when the last client lets go. Use evidence
  suited to the host's memory model. Delayed collection alone cannot
  prove a leak.
  Check the factory's public availability and required arguments,
  including defaults, against the path that initializes the namespace.
  Prove by construction where each host binding lives and how closures
  retain it across calls. Require a machine proof
  for stateful changes to capture, re-entry, observation lifetime or
  unwinding. Exercise two artifacts in one host and pass a saved callback
  between two instances of one artifact. Retain a callback that itself
  wraps a saved callback, create another instance, then exercise nested
  calls and re-entry. Match each binding and return to the
  [instance proof](../../verification/lean/KioSurface/BackendInstances.lean).
  Show how each [closure](../../verification/lean/KioSurface/Backend.md#saving-and-resuming-a-closure)
  retains free slots and receives new arguments. Keep the caller's
  pending work across a host reply. For a [linked client](../../verification/lean/KioSurface/Backend.md#replaying-calls-from-a-linked-client),
  compare the requests in order. Match each reply to the result type
  of its own application. Include the last unanswered request or the
  returned value. Explain how the renderer carries the callee, type
  stages and argument into each request. When a provider changes slots,
  trace each reference from the resolved declaration to the host binding.
  Account for different aliases of one declaration, different declarations
  of the same type, delayed code and import additions in intervening
  modules. Compare the receiving host against the selected declaration
  independently of agreement between builds. Trace retained handles
  through each supported ownership or threading mode and exercise
  sharing where permitted. Distinguish binding identity from ordering
  across threads.

Lean can prove a semantic model. Verus can check a decision extracted from
the production Rust with explicit assumptions about its inputs. Include a
failing control for each new machine-checked guarantee. Use the
[backend evidence boundary](#backend-evidence-boundary) for the executable
examples. An accepted host program exercises only that program.

### Backend evidence boundary

Keep three evidence layers distinct:

- Cross-implementation language, diagnostic, runtime, and public-interface behavior belongs in `test-data/goldens/`. Golden-owned code treats generated host-backend files as opaque and hands their directory only to a fixed independent runner protocol; that runner is the default public-interface oracle.
- A backend-specific public-host fact that the runner cannot naturally and independently demonstrate, or a durable output-layout fact, belongs in one `test-data/emissions/<backend>/<case>/` case. `HOST_INTERFACE` compiles host source determined independently from the backend spec; a mechanically-wide host may be generated only from fixed checked-in parameters, never from emitted output. `ARTIFACT_SHAPE` pins only a specified fact or a portable proxy backed by a recorded measurement. Each case carries exactly one marker; there is no registry, and duplicating a runner-proven contract is a placement finding.
- Exact private helper spellings, allocator state, and other no-filesystem invariants belong in unit or mutation tests. Delete incidental private artifact assertions rather than preserving them in a corpus.

Kio' is the phase-artifact exception to the first rule: it is specified independently of any host backend, so a golden may read or assemble Kio' when that representation, its verifier/evaluator, or the dynamic-load boundary is the subject. Harness-owned phase comparisons remain valid.

Emission cases are supplementary facade/artifact evidence. They never satisfy a runtime `(shape, backend, direction)` cell in [`audit-backend-completeness`](../skills/audit-backend-completeness/SKILL.md); those cells still require a golden or POC that runs the value across the boundary.

## Comparative backend design

A backend is evidence about a semantic rule, not the scope of that rule. When
backend work establishes or revises a reusable design decision, classify the
decision at the narrowest truthful level:

- **Universal** — the rule follows from the Kio contract independently of host
  capabilities.
- **Semantic capability cohort** — the rule applies when a host, boundary
  occurrence, or emitted artifact has a stated capability; a cohort may cross
  language-family boundaries.
- **Family-common** — every current member independently satisfies the same
  predicate and realization law. Family membership is a summary only after
  that evidence agrees, not causal evidence by itself.
- **Backend-specific** — only host syntax, tooling, or integration mechanics
  differ. A reusable semantic law discovered in one emitter is not
  backend-specific merely because that emitter exposed it first.

This classification also governs factoring. Put shared semantic policy and
planning at the universal or capability-cohort level; use a family helper only
when all family members genuinely share its contract; keep rendering syntax
and unique integration leaves in the backend.

### Kio-to-Kio identity check

Test a proposed backend policy with Kio itself as the target language. For the
host-boundary types and values it governs, with the same package and host
bindings, its public interface and value
representations should remain Kio's own: source module ownership and names,
nominal distinctions and visibility, products and sums, generic applications,
and callable stages. `Name & Age` remains `Name & Age`; `F[T]` remains `F[T]`;
`[A] A -> A` needs no foreign type witness or callable wrapper. Do not impose
an extra record, brand, factory or flattened call merely because another
target's integration requires it.

This checks interface and representation identity, not byte-identical source.
Formatting, elaboration to Kio' and lawful private optimization may change
spelling or implementation without changing the public contract. A policy
that fails this check needs a concrete host-capability or integration condition,
not an exception based on the target's name. Existing per-backend contracts
still govern their actual interfaces; this thought experiment does not grant
authority to change them. The Kio' emitter is not a hosted-Kio backend, and its
round-trip tests alone do not discharge this policy check.

### Nominal values and structural host views

Judge a public representation as a complete host workflow, not by counting
wrappers. Distinguish Kio declaration identity, the host type checker's
distinctions, constructor/projector capabilities, and the representation a
person constructs or inspects. Those are related requirements, not synonyms.
The owning contracts are [public newtype capabilities](../../specs/backends/README.md#public-newtype-capabilities),
[structural shapes](../../specs/backends/README.md#the-right-spine-walk), and
[generic substitution](../../specs/backends/README.md#generic-substitution-and-opaque-constructors).
Check them together with the applicable backend contract before proposing a
change. Kio nominality and a shared capability inventory do not by themselves
require an injective native type mapping. Distinguish contradictory specific
guarantees from ambiguous wording or a proposal for stronger native checking;
retaining an explicitly documented transparent representation does not alone
require a new decision. Conflicting promises require an explicit resolution;
neither a blanket wrapper rule nor the existing emitter settles them.

Connect each nominal operation to the [capability proof](../../verification/lean/KioSurface/Backend.md#which-newtype-operations-a-host-can-use).
Show why every public operation preserves the authorized access to values,
including conversions that change the carrier. Check construction and
projection separately. For each try a client that uses the public operation
and one that tries to use it when private. Confirm the failure is due to
the missing capability. Check the hidden witness and payload together
when the projector takes a polymorphic consumer.
Follow a renamed alias to the declaring module before selecting a member.
Use that declaration's visibility, witness order and host identity.
Distinguish a body that calls a member through an alias from a public
signature that exposes the alias and its dependencies. Check that a
second owner with the same name and payload cannot supply the operation.

Separate these occurrences in the representation argument:

- **Standalone nominal values.** For two declarations with the same payload,
  show whether the native checker distinguishes their values, which operations
  construct and project them, and the consequences of transparent payloads.
  An exported type name or constructor name alone proves no static distinction.
- **Row-typed records and sum views.** A nominal component can supply a field
  or case name in a structural host view. Where the authorized representation
  permits it, a row such as `Name & Age` can expose native payloads under named
  fields without an extra wrapper around each field. Preserve grouping, arm
  positions, repeated components and the specified key disambiguation. A label
  in one record does not prove standalone nominal identity, nor distinguish
  every other record with the same field spelling. Inspect same-leaf types
  from different modules as well as collisions within one row.
- **Restricted nominal values.** A field or pattern name does not grant access
  to a hidden payload. Check construction and projection independently, in
  both directions, including opaque, one-member and existential cases.
- **Host-selected types.** Distinct `host type` declarations may deliberately
  share one native binding. Preserve declaration-keyed operations without
  inventing native value brands solely to make those bindings different.
  This does not remove declaration, constructor or selection witnesses needed
  to preserve exact type relationships in the documented interface.

#### Preserve construction and inspection capabilities

Language-appropriate nominal checking does not relax constructor or projector
visibility. Check the two capabilities independently in every public view. If
`A` has public construction and projection but `B` has public construction only,
a view of `A & B` may expose A's payload and an opaque B value; it must not
expose B's payload as an ordinary readable field. Conversely, a public
projector with a private constructor permits inspection, not fabrication from
the payload. An initializer, writable field, pattern, cast, tuple conversion,
sum conversion or serialization helper must not introduce the missing
operation. Passing, retaining or replacing an existing opaque value does not
itself expose its payload or construct a new nominal value from that payload.

Apply this law to standalone values, row fields, sum alternatives, recursive
and existential values, and generic or callback boundaries. A convenient
structural presentation must retain opaque components where their access
restrictions require it. Check each direction of a conversion separately;
the existence of a public constructor does not authorize its inverse.

Use the host's ordinary encapsulation mechanisms. Do not promise protection
against deliberate unsafe casts, reflection or intrusion into clearly private
implementation details, but do not make such intrusion part of the ordinary
API. A normal public field or payload alias is not an acceptable substitute
for a hidden projector, nor is an ordinary public initializer a substitute
for a hidden constructor. Document and test the actual boundary in dynamic
hosts as well as statically typed ones.

Trace each applicable occurrence through direct calls, generic substitution,
callbacks and host-owned opaque containers. The ordinary named record API and
any distinct canonical carrier must interoperate through the documented
interface. Never repair incompatible concrete and generic representations by
assuming an operation to map an opaque `F[T]`. Assess named construction,
access and native patterns as part of the ordinary host workflow, separately
from optional interoperability helpers. Justify conversions and their allocation
and effect costs when a different presentation needs them.
This also constrains any proposal to make only standalone values nominal.
Check projection and reconstruction with a type parameter instantiated to a
nominal row component, then use that component standalone and inside `F[T]`;
round-tripping only the entire row can miss a component-level mismatch.

Prefer ordinary host records, tuples, variants and nominal types where they
express the required contract. Justify additional wrappers, brands and helper
layers by the guarantee or capability they provide. Conversely, convenience
does not authorize dropping a promised distinction or exposing hidden data.
For static and optionally typed hosts, separate what the checker rejects from
the host's documented responsibility; for dynamic hosts, do not claim static
enforcement or introduce blanket runtime validation.

Follow the [human-centered host-interface principle](../../DESIGN.md#human-centered-host-interfaces).
Extra static distinctions must justify their cost to ordinary host
authoring; maximal static checking is not an independent goal. When both
members of a nominal type are public, compare a native wrapper with a
transparent payload and, where useful, a readable type alias. Evaluate a
type alias's naming and documentation value separately from static protection:
it can help even when it introduces no additional native type distinction.
Evaluate a singleton alongside the record containing it: a host may naturally
represent `A` as `{ a: payload }` and `A & B` as
`{ a: payloadA, b: payloadB }`, with
ordinary field access. Neither this example nor a transparent singleton is a
universal layout rule. Preserve constructor/projector access and coherent
generic use, and make any loss of native checking explicit.

For sums, show ordinary construction, inspection and matching of several
alternatives. Compare native variants or tagged objects with convenient
helpers over a binary sum representation. An internal nesting of `Either`
does not itself justify requiring hosts to manipulate that nesting at every
use, nor does it alone justify another public carrier and conversion API.
Assess the complete workflow, generic compatibility and conversion cost.

Review both valid workflows and attempted misuse. Include constructing and
reading a row, interchanging same-payload standalone declarations, same-leaf
declarations across modules, hidden-member access, and a structural value under
an opaque generic constructor. Classify the expected result against the
authorized contract before running the check. A green compiler probe proves
neither usability nor that an unintended conversion is rejected. Apply the
[propagation gate](#decision-record-and-propagation-gate) to every relevant
backend and occurrence; share the semantic obligations, not identical wrappers.

### Backend quality and implementation cost

Prefer trustworthy, maintainable backends and usable host APIs over maximal
speed. Required semantics, ownership, callable stages, stack safety and
practical generated-code scaling remain acceptance obligations. Distinguish
those properties from an optional technique that improves speed, allocation
or size. A known optional win may be declined when its added implementation,
review and maintenance burden is not worthwhile: record the known benefit,
simpler realization, concrete extra state or invariants, and conditions that
would reopen the choice. No fresh benchmark is needed merely to rediscover
that win. This does not excuse a broken required property, unexplained large
resource gap, or unmeasured complexity retained for speed.

Use the existing [performance inventory](implementation.md#compiler-performance-architecture)
and shared backend guidance to discover relevant mechanisms and decisions.
Keep durable rationale, applicability conclusions, measurements and their
limits in [evidence](../../evidence/README.md), organized by subject; retain
current rules and procedures here and public contracts in the specs. Link the
owning evidence record instead of copying receipts into topics or skills.
The record identifies the concern, preconditions, actual owners and consumers,
evidence and reassessment conditions. Sharing earns credit when one owner
implements a common decision; host-specific rendering and representation
leaves may remain local.

The [semantic propagation gate](#decision-record-and-propagation-gate) still
covers every applicable backend and distinct occurrence. One shared owner's
causal evidence may serve its actual consumers, but does not replace their
required executing workflows. Reuse evidence while its source, representation,
workload and toolchain assumptions remain relevant. Structural absence of a
cost can be established from the path; a claim that a host optimizer removes
generated work needs appropriate artifact, operation or runtime evidence.

At admission, account for relevant inventory entries and shared API and
architecture decisions through inheritance, independent realization,
structural absence or an explicit optional-cost trade-off. Accounting does
not require copying every technique or repeating its historical experiment;
unresolved required evidence still blocks completion. At change time,
reassess affected decisions, consumers and exclusions, including opportunities
to consolidate duplicate semantic work. During audits, challenge a bounded
selection using new backend lessons, changed assumptions, weak evidence or
previously unexamined owners. Record the selection, outcome and limits so
later reviews can vary their attention. Improvement includes simplifying and
removing unnecessary machinery. Existing scope and contract-authority gates
still govern follow-up work.

### Stable host release and capability floor

Backend admission, and any explicitly authorized re-baseline of an existing
backend, freezes a host-language release choice before an emitter mechanism is
selected. Choose the newest appropriate maintained GA/final stable release
line: the newest maintained stable LTS where that ecosystem has an LTS
convention, and the current stable line otherwise. A capability is admissible
design evidence only when it is part of that GA/final stable surface, is usable
through either the stable defaults or ordinary stable source pragmas,
manifest/edition declarations, or language-mode settings carried by the
emitted artifact or host build, works across the same package/module boundary
as the generated facade, and is available in every runtime or toolchain class
the backend contract admits. Preview, experimental, release-candidate,
nightly-only, unstable feature-gated, and experiment-only opt-in capabilities
such as `GOEXPERIMENT` do not qualify.

Keep the emitted artifact's concrete, ecosystem-native **language floor**
(language edition, standard revision, compiler series, or runtime line) separate
from the exact repository toolchain resolution. A directly mise-managed tool's
exact release is declared in the mise configuration and locked where that
backend supports locking. When mise manages an installer that delegates the
real compiler/runtime installation, the installer and delegated sub-toolchain
versions are both explicit in the mise configuration or its visible install
hook; do not claim the lock records a version it does not resolve. The floor is
a host compatibility contract justified by named stable capabilities and names
every ordinary stable source pragma, manifest/edition declaration, or
language-mode setting required to use them. The repository resolution makes
development and CI reproducible.

At admission or an explicitly authorized re-baseline, run the backend under
that exact repository resolution and separately prove the floor with either the
real floor toolchain or a compiler mode that truthfully enforces it. The floor
evidence compiles both the emitted artifact and the complete host-language fence
set with exactly the named non-default stable pragmas, declarations, and modes
in force, and with no preview or unstable experiment enabled. Merely passing
under a newer compiler without enforcing that floor and those modes proves
neither. Once accepted, the floor is fixed; moving it is an explicit
compatibility change with its own authority, migration analysis, specs, docs,
and evidence. Exact repository-resolution updates remain the reason-driven
domain of
[`upgrade-deps`](../skills/upgrade-deps/SKILL.md).

This admission rule does not automatically re-baseline an existing frozen
floor. Generation baselines live in the shared build-target catalog and retain
their documented floors independently of installed development tools. Resolve
the selected baseline before artifact caching; include it in every affected
emission profile. TypeScript's declared baseline also selects its JavaScript
runtime baseline, so equivalent JS/TS selections preserve shared runtime bytes.
Use the compatibility environment mapping and bounded witnesses in
[`TESTING.md`](../../TESTING.md), and the independently invocable
[`refresh-target-language-compatibility`](../skills/refresh-target-language-compatibility/SKILL.md)
workflow. Current-tool success is not floor proof, a later patch witness does not
prove all earlier patches, and an unavailable historical tool never silently
changes the contract. Audits report direct emitted-feature/floor contradictions
and missing evidence separately.

Release choice and facade fidelity have different semantic scopes. Release
selection is universal backend governance; concrete version syntax and
toolchain integration are backend-specific. Preserving a public relationship
is a semantic capability rule: when the selected stable host, under the named
stable artifact/build modes, can express that relationship at a boundary
occurrence across every runtime/toolchain class the backend contract admits, a
private erased body, the discovery backend's family, or compatibility with an
older release cannot justify replacing it in the public facade with `Any`,
`Object`, `any`, unchecked casts, or a less usable generated shape. Establish
each occurrence independently and place shared planning at that capability
level rather than at a language-family label.

### Revisiting host-language workarounds

When a host-language constraint motivates an API compromise or implementation
workaround, record it in
[`evidence/backend-decisions.md` § Host-language constraints and reconsideration](../../evidence/backend-decisions.md#host-language-constraints-and-reconsideration).
That section is the canonical inventory: give the exact constraint, the
generation baselines it applies to, the chosen design, and the native alternative
it prevents. Link existing detailed evidence rather than duplicating it.
Verify current upstream specifications
and stable releases before choosing or reaffirming that design. A restriction
of the selected baseline is not necessarily a restriction of the current
language; testing only the pinned toolchain cannot establish the latter. When
native constraints affect a design, proactively inspect newer language releases
and report relevant implemented features with primary sources and exact status.
For any baseline proposal, distinguish **adding** a baseline while retaining the
older one from **raising or replacing** the minimum and dropping older support.
State the resulting supported selections, host compatibility and migration impact,
and implementation, testing, and maintenance costs. Before adding a baseline or
raising a minimum, review the entire affected backend for other improvements
made possible by the newer native version, not only the motivating feature.
Examine public API, type representation, generics and callbacks, module and
package visibility, runtime and helper simplifications, and meaningful
performance opportunities. Record what can be removed or improved, which
changes are adopted, and why any remaining machinery is retained. Compare
released candidate versions beyond the first one containing the motivating
feature: record their exact versions, additional useful capabilities, support
and tooling evidence, and compatibility and maintenance tradeoffs, then justify
the proposed destination. Do not select the newest version solely because it is
newer or rely on unimplemented proposals. The current catalog has one concrete
baseline per target; another configuration requires explicit authority. Compiler
test endpoints remain distinct from generation baselines.

Record concrete reasons to revisit the decision when upstream evidence supports
them: a documented language proposal, an accepted change, or an implemented
capability that could remove the constraint. Cite the primary source, distinguish
its status from released support, and state which relationship must become
expressible. Do not invent possible language features or predict release dates.
Keep current behavior in the backend contract. The canonical inventory records
the rationale, primary-source evidence and reconsideration conditions; detailed
unsettled design proposals remain in research notes. If there is no concrete
upstream development to watch, say so rather than inventing one.

During backend audits and compatibility refreshes, and before recommending a
new generation baseline, read the affected inventory entries and check whether
their conditions have been met or the upstream proposal has changed. Record
the review outcome there, including remaining constraints. Report opportunities to
simplify public APIs and remove obsolete machinery. A new capability prompts
reassessment, not an automatic change to pinned baselines or approved host APIs;
the normal authority and native-validation gates still apply.

### New assumptions about a host

Consult the maintainer before setting a new precedent for what a backend
may omit, replace or assume about a host, even when public signatures stay
the same. Explain what a caller can observe and which checks the change
could lose. Apply a settled decision independently wherever its assumptions
hold.

Compare the proposed implementation with the ordinary path. Trace demand,
side effects, captured values and the checks the host compiler or runtime
performs. For example, a function that can never receive its last argument
can still be obtained, partially applied and kept alive. Replacing its body
can remove the only use that checks a provider's signature. A clean build
alone cannot distinguish a correct call from a missing one.

Show where an existing decision covers those consequences, or present the
choice and alternatives before implementation. Ordinary host spellings and
refactors preserving the same obligations need no new decision. The
[host version rules](specs.md#host-version-support) apply independently.

Exercise the changed path with an independent client. Where the host or
runtime checks an interface, deliberately supply a wrong type or argument
mapping and verify rejection at the check in question. A rejected client
alone cannot show that a generated adapter still invokes the right method.
For unchecked interfaces, show that the test detects a broken binding.
When effects or lifetime matter, check their order or retain and release
the resulting value, even when the last call cannot run.

### Decision record and propagation gate

Start with the host author's task, even when a report names one language
or suggests a particular fix. For a report, establish what happened from
the caller's evidence or a reproduction. Before recommending a remedy, check existing
decisions and trace the requirement across backends and platforms. Look
for other ways the same task can fail. Apply a settled decision wherever
its conditions hold. If a choice remains, present it once at that scope
and show the consequences in host code.

For a material problem, explain both what produced the result and how it
could pass the existing checks. Which example, test or review should have
exposed it? What did it actually observe? State what is unknown. Address
each demonstrated cause at its owner. [Check the guidance and audits](../skills/review-commits/SKILL.md#instruction-and-audit-coherence)
at the levels affected, including how an author finds the rule. Change
instructions when they leave a gap. Show how the correction catches the
original problem and handles a nearby case where the distinction matters.

Authority comes first. An authorized host-observable law belongs in the
normative specs at its semantic scope. A contract-preserving implementation
invariant belongs in shared code, tests, and the owning engineering topic. A
proposal or ambiguity still requires user authority before implementation.
Emitter behavior, tests, audit findings, and similarities among peers are
evidence; none can create or broaden a behavioral contract, and discovering a
shared defect does not authorize fixing unrelated occurrences.

Keep backend authoring practical across dozens of targets. Use
[DESIGN.md](../../DESIGN.md) to judge the experience a caller should have and
the [backend contracts](../../specs/backends/README.md) to determine what
callers can rely on. The authoring guidance explains how to apply those
principles. When several emitters need the same decision from the same facts,
give it one implementation in the shared backend code. Start with the existing
[boundary planner](../../kio-rs/src/backends/boundary_facade.rs) for decisions
about public signatures and names. Consume its answer wherever the decision
applies, including signature history. Keep native spelling and presentation
in each emitter when host languages differ.

A tested helper that implements a settled contract gives a new backend an
established choice to reuse within that contract. Point authors to its owner
and keep the detailed cases with the code and tests. A materially different
host constraint or a proposed contract change reopens the decision. When the
decision changes, trace its consumers and exercise the affected host interfaces.
Write independent host tests using the name or operation a caller expects.

For each settled reusable backend decision, preserve its rationale and
evidence in the appropriate subject record under [evidence/](../../evidence/README.md).
Record the governing authority, backend-neutral law, rejected alternatives,
semantic applicability predicate, open-world and evaluation consequences,
evidence, and the normative, implementation, test, guidance and audit
destinations. Current public contracts remain in specs; current procedures
remain in topics and skills. Link the record from those owning instructions
without duplicating it.

Build the propagation ledger by enumerating every shipping backend and every
semantically distinct occurrence to which the predicate may apply. The current
backend-completeness shape matrix is a starting inventory, not permission to
skip a distinct occurrence. Split an occurrence only when the rule can observe
the difference, and do not manufacture impossible host/shape cross-products.
If one feature changes how another is generated or checked, test a
representative case that exercises that interaction. Reuse that evidence for
combinations that follow the same path under the same constraints.
For each row record three independent results:

- **Applicability:** `applies`, `not applicable — <failed predicate>`, or
  `unresolved`.
- **Conformance:** `conforms`, `change required`, `not applicable`, or
  `unresolved`.
- **Evidence:** `unassessed`, `mechanism fact`, `predicate proof`, `partial
  workflow`, or `complete workflow`.

An applicable row closes only as `applies / conforms / complete workflow`; a
non-applicable row closes only as `not applicable / not applicable / predicate
proof`. Grouping rows by family is valid only after every member reaches the
same result. Public specs state only implemented current behavior, so a
normative shared law lands with its conforming implementations and evidence;
rationale, proposals, and incomplete rows remain in their engineering or
tracking homes. An owned incremental residual does not close the overall
propagation gate.

Every new backend repeats this gate against every universal rule and every
shared rule whose semantic predicate applies. It references the shared
normative heading (including any `**Applies when:**` clause) and records only
its host realization on the per-backend page; it does not copy the general law
or state behavior its implementation does not provide.

The skin's **backend-neutral structural conventions** have one code home each. Prepared boundary topology and live execution provenance live in [`crate::backends::boundary_facade`](../../kio-rs/src/backends/boundary_facade.rs); reusable conversion and structural helpers live in [`crate::backends::skin`](../../kio-rs/src/backends/skin.rs) and its neighbours. Participating emitters consume the narrow planning surface or pure helper their independently classified representation requires; a backend-specific realization remains explicit where the host's representation calls for one:

- The **right-spine walk** over `&` / `|` is a pure `Type` operation — [`Type::right_spine_product`](../../kio-rs/src/ast.rs) / `Type::right_spine_sum`; emitters call it directly (Rust's `right_spine_walk_*` collect the borrowed walk into owned slots for its private body conversion).
- The **3-step key fallback** applies when the host facade exposes keyed
  fields, cases, patterns, or presentation helpers. Prepared facade topology
  selects its bare / qualified / positional `SemanticKey` once; an applicable
  backend renders that exact key against its identifier or object-key syntax.
  A canonical positional carrier such as Rust's binary `Product` / `Sum`
  consumes the prepared payload topology and site identity but has no keyed
  presentation to render. That describes its planner inputs, not a usability
  exemption for ordinary row or variant APIs; apply the native-representation
  comparison above. A public emitter never repeats the candidate walk or
  resolves a bare leaf from ambient package contents. The pure `skin` helpers
  remain available only to non-public/internal conversion code whose input is
  not a prepared facade occurrence.
- **Boundary conversion** consumes the prepared callable topology and paired execution layouts; target-specific converters realize those plans against each host's representations. A function value's parameter leg reverses the conversion direction through the shared `skin::FfiDir::flip` rule. Canonical value structure lives in `value_plan`; Rust also retains the pure `right_spine_walk_*` helpers for its private marker-directed conversion. Haskell's native converter uses its prepared facade and `HaskellShapes` type renderer. TypeScript reuses JavaScript runtime emission.
- The **prepared boundary facade** is the sole public shape catalog. It records semantic uses, generic structural shell identities, exact nominal dependencies, declaration-head stages, paired live execution layouts, and retained source-compatibility provenance once. Every backend consumes the applicable facts for its public host contract and keeps only host syntax and private erased-body conversion leaves locally; a backend without keyed presentation need not consume the shell's semantic-key identity. A retained site keeps frozen semantic declarations but cannot acquire package execution authority; a backend may render only an explicitly deprecated, genuinely optional compatibility shim when its removal policy requires one.
- Rust's marker facade follows Kio's binary product/sum tree compositionally:
  `KioProduct<A,T>::Facade = Product<A::Facade,T::Facade>`, so substituting
  `T := KioProduct<B,C>` produces
  `Product<A::Facade,Product<B::Facade,C::Facade>>`. Haskell's native fold has
  the analogous right-nested equation. These are backend realizations, not a
  family-wide choice between flat and recursive public structural carriers;
  each backend's specification owns that representation decision.
- The Haskell emitter gives a parametric source newtype one **declaration-stable nominal head** wherever it represents the newtype as typed host code. Saturation, facade-vs-native-body reachability, and payload classification (ordinary function versus dictionary-shaped function included) must not choose a different identity on those typed paths. Haskell keeps only nullary, nonrecursive, nonexistential newtypes transparent there; parametric, recursive, and existential declarations remain nominal, with public construction and projection mediated by the source members' wrappers.
- The **`host_descriptor`** contract shape lives in [`crate::host_descriptor`](../../kio-rs/src/host_descriptor.rs); `render_js_host_factory_prelude_names` and `render_rust_host_trait` render it in their own surface syntax.
- **Opaque host-type bindings are declaration-keyed but non-injective.**
  The exact module path and declaration name select the descriptor entry and,
  where exposed, the host binding entry; they do not require different host
  representations. Any compatible entries may select the same concrete host
  type or type constructor. Never synthesize a wrapper, brand, tag, defined
  type, `NewType`, or marker solely to mirror distinct opaque Kio identities
  in the host language. Such nominal machinery is appropriate only when
  required by an explicit Kio nominal type or by an independently justified
  target representation. An independently authorized declaration-scoped
  adapter for a relationship the host cannot state is assessed under its own
  narrow scope and failure or unsafe invariant; this paragraph neither
  authorizes nor claims that such an adapter exists.
- **Prefer host-selectable bindings, then overridable defaults.** A fixed
  backend mapping is the fallback only after comparing similar host languages
  and existing Kio backends and establishing that the target cannot expose a
  truthful, reasonably usable configurable surface. Record that comparison
  and decision in the emitter's module documentation, and state the
  host-visible policy in the backend spec and host guide. A backend may publish
  defaults or a fixed table organized by `role(...)`, but that table is an
  explicit backend FFI policy: the Kio role itself still admits syntax and
  never semantically chooses or infers the host representation.

#### Target options

See [runtime checks and thread safety](../../evidence/backend-decisions.md#runtime-checks-and-thread-safety) for two examples of deciding which hosts need an option.

Before adding a `target` option for one language, describe what the host
author gains. Check every other shipping backend for the same need, including
hosts outside the original family. Does the host already meet it by default
or through another setting? Would an equivalent option help? What concrete
constraint makes it irrelevant? For example, in a `naming` block, Rust's
`crate` and Swift's `module` both let the host choose the name used in source
independently of the package or product.

Use the decision record above to explain the proposed scope. Surface useful
extensions beyond the approved contract for a decision before implementing
them. Apply the propagation gate to every backend covered by the decision.

When adding, changing or removing a `target` option, update
[`add-backend`](../skills/add-backend/SKILL.md) or the authoring guidance it
links to in the same commit. Include nested settings, choices and defaults.
Point authors to the [per-target contract](../../specs/package.md#per-target-keys),
relevant backend specs and any shared implementation. Explain how to decide
applicability and test the observable effect. Retire obsolete instructions
and update affected audits in the same change.

#### Semantic slots and native parameter grouping

Keep normalized Kio type equality, semantic slot planning, and native callable
presentation separate. `host fn first(x: A, y: B) -> C` and
`host fn second(pair: A & B) -> C` have the same normalized Kio function type;
their native interfaces nevertheless preserve two parameters versus one
product parameter. Consume the prepared source-parameter partitions rather
than choosing the native argument list from a flattened semantic slot count.
The normative rule and host-specific realizations live in
[`specs/backends/README.md` § Function-type FFI canonicalization](../../specs/backends/README.md#function-type-ffi-canonicalization).

Keep argument positions separate from local bindings. A wildcard `_`
consumes a slot and its argument still evaluates in order. It introduces
no local to capture. Use the ordered slots in each call group for arity
and the resolved references in the body for captures. Searching emitted
text can mistake part of another name or a string literal for a reference.

Reuse the existing paired presentation/execution layouts for signatures,
aliases, and both conversion directions. Check direct calls, function values,
callbacks, newtype members, and retained declarations separately. Declaration-
head groups may be compacted by the authorized facade, but a returned callable
retains its own application stage and effect timing. Preserve the distinction
between a direct canonical Unit domain and a generic value parameter later
instantiated with Unit. Source grouping governs native presentation only; it
does not change Kio call inference, type equality, or the dynamic loader's
canonical descriptor protocol.

For displayed value parameters, use
[`CallablePresentationLayout::escaped_parameter_names`](../../kio-rs/src/backends/boundary_facade.rs)
over the prepared native partition. Supply the target's casing, escaping and
lexical constraints, then use each allocated name in its declaration and
corresponding implementation operands. Derive helper names from the same visible
parameter partition for current and retained declarations. Exclude a
canonical Unit group with no public slots. Keep Unit inside a larger group
and arguments specialized at Unit. Compare a sealed declaration with a
variant that moves a written Unit between groups without changing the
ordered list of names.

Prove native grouping with independently authored host calls and actual values,
not just equal normalized signatures or emitter/runner agreement. Include
split-versus-product parameters, nested products, substituted Unit, and a
callback or returned-callable control. A host-specific shell required by a
native arity limit needs its own documented realization; a family label alone
does not justify flattening a product parameter.

#### Facade topology and execution provenance decision record

The exact live or frozen signature owns each boundary's semantic stages and
dependency closure; only a live site carries package execution authority.
Retained declarations remain optional, deprecated source compatibility
surfaces under the applicable backend contract. Preserve that distinction in
shared preparation and every consumer.

The [decision and propagation evidence](../../evidence/backend-decisions.md#facade-topology-and-execution-provenance)
records the governing spec, rationale, open-world argument, backend/occurrence
ledger and focused workflows. Reassess affected rows when the contract,
representation or consumer path changes; the record does not authorize a
different public contract.

### Retained host declarations

Classify each emitted host-visible declaration and dependency by provenance.
It is **live** when the current bridge-selected surface reaches it, and
**history-only** only when its sole provenance is a removed declaration
recovered from sealed `*.sig.kio` history. Provenance joins per declaration:
live dominates history-only. A declaration reached by both remains live and
must not be deprecated merely because frozen history also reaches it.

One exact nominal identity also cannot merge incompatible declaration epochs.
The live declaration wins over an incompatible retained snapshot and every
retained root that depends on that snapshot is omitted; if two retained epochs
conflict, every root depending on that identity is omitted. Never union,
intersect, widen, or choose one epoch by encounter order to keep such a root
nameable. The normative rule and per-backend source impacts live in
[`specs/backends/README.md` § Incompatible retained declaration epochs](../../specs/backends/README.md#incompatible-retained-declaration-epochs).

History-only material is source-compatibility facade only:

- Every host-visible history-only declaration — the removed root and every
  history-only alias, nominal or structural type, constructor, helper, or
  other transitive facade dependency — carries the target's recognized
  deprecation marker.
- A host written against the current package implements, provides, and selects
  only live items. A retained callable is optional either through genuine
  structural omission or a real default. A retained associated type, type
  binding, facade type argument, or other type choice is optional through a
  real default or imposes no selection at all. Retaining old generic arity by
  forcing a new host to choose a placeholder type is not optional.
- History-only material contributes nothing to loader requirements or
  matching, current-host completeness or validation, live host adapters,
  exports, package-handle capabilities, executable package routing, or live
  facade execution/conversion plans. A retained callable may exist only as an
  explicitly deprecated, genuinely omittable structural member or as an
  unconditional trapping compatibility default. Host source can name and
  directly call a supplied structural member or the trapping stub, but neither
  is package functionality and no package path can invoke it.
- If the target cannot keep an old spelling available while making it both
  omittable by a new host and visibly deprecated, omit it. Document the
  resulting host-source compatibility break through the ordinary concrete
  caveat banner and emitter mutual-citation rules; never preserve it by making
  the removed item mandatory again.

The **generic structural-shell identity** is backend-neutral
([`specs/backends/README.md` § Generic structural shell identity](../../specs/backends/README.md#generic-structural-shell-identity)):
`FacadeShellId` contains only product/sum kind plus ordered semantic keys;
payload types remain generic arguments at each use. Neither payloads nor
namespace occupancy can change that identity. Use it to share a structural
declaration or construct a native value directly. For names that callers see,
apply the [public naming rules](#source-names-and-interoperability) and
allocate competing claims through the shared historical rules. A reversible
encoding can distinguish owners internally even when their public names use
the same words.
Distinct native views may represent the same semantic type where the approved
facade contract provides the required conversions; that does not change the
identity of a shared shell.
The per-signature boundary-wrapper *leaves* that resist sharing — a product as
a JavaScript object versus a Rust struct, private binary-versus-flat body
conversion, and per-backend sum values — remain each emitter's, per the shared
spec's § Per-backend obligations.

Readable-first budget selection lives in `skin::budgeted_mint_name`: at most
64 UTF-8 bytes retain the existing spelling; longer names lazily render their
complete owner's established digest spelling. Rust uses it for private body
shapes and Python for private support-file locators. The helper does not choose
identity bytes or merge collision policies. Java checks the complete
classfile name, including `Shapes$<name>$Builder.class` for a wide method's
argument class. Allocate that class by method identity and its builder
method in the receiver's own scope. Check whether slot types repeat before
erasing method type variables. Use a digest only when the component would
exceed the native limit and check the shortened name for collisions.
Apply target limits to the complete emitted filesystem or linker identity,
including enclosing names and fixed companion suffixes; bounding individual
components does not bound the whole.
Java's ordinary first-class stage heads use the shared ValuePlan readable
presentation of the same factored identity (`KioForall_Type_Fn_T0_T0` for a
polymorphic identity). The exact identity and readable spelling share one
iterative scope/kind traversal; full identities still drive the existing
over-budget digest and collision checks. Python and Swift keep their exact
internal stage symbols behind their ordinary host-facing views.
Go allocates public shape names by their keys and records the underlying
identity separately. Swift uses structural support types, Haskell uses
its documented primary identities, and JavaScript, TypeScript and Python
public names do not use this private naming budget. Adding unrelated declarations cannot select a
different public spelling. Keep boundary and collision guards in unit tests;
[`exec_wide_product_mint_name`](../../test-data/goldens/00_success/exec_wide_product_mint_name/)
exercises real native artifacts, and Java's
[`bounded_public_type_names`](../../test-data/emissions/java/bounded_public_type_names/)
compiles long product, sum, and forall declarations beside a readable control.

**Haskell body polymorphism.** Native body polymorphism preserves Kio's one-binder application tree through
two deliberately different representations. A statically known declaration
may use its direct Haskell scheme: adjacent declaration groups `[A][B](p: P)`
followed by an effectful body returning `R` use
`forall a. forall b. P -> m R`.

The resolved type alone does not locate the body action. Effectful declarations
can have the same call type `[A] P -> [B] Q -> R` while placing that action at
different stages. If `[B](q: Q)` is another declaration group, the direct
scheme is `forall a. P -> forall b. Q -> m R`: the body runs only after `Q`.
If the declaration groups end after `[A](p: P)` and its effectful body returns a
value of type `[B] Q -> R`, the direct scheme is
`forall a. P -> m (forall b. m (Q -> m R))`: that body runs after `P`, and the
returned first-class value supplies the later uniform binder stage.

An escaped or otherwise first-class polymorphic value uses a uniform internal
callable ABI with one monadic stage per `forall`. Thus `[A][B] P -> R` is
`forall a. m (forall b. m (P -> m R))`. An adapter from a direct declaration
pure-lifts the two work-free type stages and leaves the declaration call at the
value stage. Both `[A] P -> [B] Q -> R` declarations above adapt to
`forall a. m (P -> m (forall b. m (Q -> m R)))`: the first pure-lifts the
work-free stage after `P`, while the second preserves its real action there.
This uniform representation keeps same-typed values substitutable without
consulting their origin.
Boundary wrappers introduce or consume these internal stages while keeping
type parameters out of the term-level host ABI. In particular, the compact
native `forall`s in a public host-record field are its host-facing scheme, not
the representation of a first-class callable inside the package body.

Haskell renders package bodies at native types. Fallible reconstruction and
representation operations propagate `EmitError` failures; they do not select
another renderer. Violations of already-checked literal or conditional typing
invariants panic as compiler bugs. Private universal carriers and boundary
conversions remain implementation support.

Haskell exports functions, nominal heads and named row patterns from their
source-owner modules. Host capability classes and nominal member operations
have their own public modules. Anonymous compound positions use the
declaration-local view modules and patterns specified in
[Haskell item naming](../../specs/backends/haskell.md#item-naming).
Public name allocation operates in each native scope and replays sealed
signature history. Private core symbols and rank-N helpers have separate
implementation names.

The independent Haskell runner constructs public module paths and declaration
names from the protocol's source identities and the configured package
namespace. Its [ABI spelling rules](../../ci/infra/kio-test-runner-rs/src/haskell/abi.rs)
and native host programs exercise qualified capability instances, ordinary
tuples, and declaration-local patterns.

The body targets one **universal erased value model**, the conformant floor every emitter reproduces:

- `atomic` (host-primitive passthrough) · `closure` (n-ary) · `sum` (tag + payload) · `product` (slot vector) · `unit` · `host-ref` · `erased-poly` (an erased reference type, e.g. `Rc<dyn Any>`).

Kio type-directed dispatch drops in the body: a well-typed Kio' body is
parametric. An erased execution interface may still carry compiler-derived
private representation witnesses where exact native construction requires
them. Those witnesses follow the declared type arguments and lexical binders;
they neither add public term-level type arguments nor infer types from runtime
payloads or inspect opaque host constructors. This representation plumbing
must not introduce a Kio typecase or change the computation's meaning.
The **application tree does not drop**. Each canonical `Forall` binder is one
semantic abstraction/application boundary, and Routed records each
elimination either in a direct call's ordered `type_args` or as one nested
`LowTypeApplication`. For each direct, escaped, or computed occurrence, the
emitter preserves every semantic boundary, its order, and its evaluation
effects under the current applicable contract. Host type abstractions,
callable stages, erased wrappers, and compaction are occurrence-specific
realizations; family membership and body erasure never select among them.
Computation stays at the exact boundary that exposes it and cannot cross a
later type or value application. The facade follows the current shared and
per-backend contracts. **JS** uses canonical binary product/sum objects,
unit `null`, and complete nominal carriers in both body and public positions.
Nominal construction and projection preserve the declared visibility; they
are not erased to payload identities (see the
[`js/emit.rs`](../../kio-rs/src/backends/js/emit.rs) header). Erasure applies
only to the body representation, **never** to the skin or evaluation order.

When an occurrence uses native host type abstraction, audit its direct and
first-class realization independently and record it in the decision ledger;
do not infer a family-wide callable ABI from that mechanism. Boundary adapters
retain the documented facade and evaluation behavior for that backend.

A higher-kinded carrier `F[A]` adds no HKT-specific representation to an
**erased body**. JS realizes that fact directly. Static members of the family
also use one private universal representation, but that does not make an
arbitrary native facade application equal to the universal value and does not
remove the typed boundary conversion. Each public skin must state the exact
constructor/application relation it can actually enforce.

Rust uses the constructor's associated `Apply<A, ...>` marker uniformly across ordinary and rank-N signatures. Its `Facade` supplies the Rust value and its codec crosses the erased boundary. External constructor witnesses can select `KioEncoded<C>` to implement a substitution-stable native representation. Test both abstract and direct instantiations through an invariant host-owned container. A semantic function has one descriptor, including a Unit or product domain. Preserve native method arity and ordinary callback leaf views through typed conversions, exercising both directions across higher-rank and existential results.
Go, Swift, and Java keep their separately
documented public carrier mechanisms; a Rust proof is not family-wide
realization evidence.
Allocation, cloning, performance, debugging, and layout effects remain
separate observable questions and require their own evidence.

**Rust erased-mode body lowering at the construction site.** When a Kio lambda literal flows into a polymorphic-newtype-payload constructor — `Monad.mk[Box](.[A][B](m, k) { k(Box.get(m)) })` — the bound types and value parameters use the universal representation while the nested callable stages follow the payload type. The selected constructor application supplies its native facade and typed storage codec while the body retains the opaque token. This behaves identically to a typed-throughout version because the typer rejects any operation that depends on a specific instantiation of `[A]` or `[B]` (binder-uniformity).

The `RuntimeSupport::EmbeddedFile` convention names shared body fragments once in an emitter-written file rather than inlining them at every call site. Rust uses it for the private storage operations behind `KioStoredValue`; generated `KioType` conversions are the typed seam and raw erased-token construction/downcast remains crate-private (default `Rc`, thread-safe `Arc + Send + Sync`). Go's erased body uses the same convention to name the canonical `Unit` (`struct{}` — Go has no built-in unit value) once in `kio_runtime.go`.

Go's erased body is statement-oriented. `go/emit.rs` lowers into a `GoBlock` plus an explicit destination (`return`, assignment, or discard), materializing non-trivial children into deterministic per-function locals in source order. `let`, conditional, and match therefore become ordinary Go statements instead of nested call-once closures that simulate control flow; Kio function values and bounded helper or typed-skin conversions may still require closures. This shape is load-bearing: rebuilding expression-valued control flow from call-once closures makes nested Kio terms into nested Go inliner inputs. [`wide_label_statement_lowering`](../../test-data/emissions/go/wide_label_statement_lowering/) pins the recorded Go artifact proxies — bounded call-once IIFEs and generated-line length — while the typed FFI skin remains unchanged.

## Target output modes

Every host supports `output package` (the default) and `output source`.
The [target contract](../../specs/package.md#per-target-keys) separates
native packaging from code generation. Keep the public API, abstraction
boundary, baseline, runtime and typing files identical. Classify files by
their role when emitting them. Use the same visibility data to generate
both the packaged interface and the source layout. Validate explicit names
in both modes and apply path and installation checks to the files in use.

Start with the host's conventional project layout. The package root can
also serve as a source root when ordinary discovery selects the intended
files. If a common source glob picks up a manifest or build script, prefer
a separate source root. Check whether a configurable name can place
sources under a directory the host skips or uses for tests, resources
or build output. Account for enclosing projects that also scan the generated tree.
Explain departures from native defaults.

Before moving a path, check
[host compatibility](../../specs/backends/README.md#host-api-stability) in
each output mode. Trace the old path through manifests, client builds,
runners, caches, examples and snippet checks.

Exercise both compilers, formatter round trips, completion, invalid values,
signature replay, `build --check` and a package → source → package rebuild
with and without caches. Compare all retained files. Use a host-owned build
outside the output directory to import two generated packages, pass a
generic callback and observe nominal privacy. Run native type checking
where available. Verify the independent choices of baseline and naming.

## Package namespace

Apply this section when changing any target field or emitted layout that
affects how a host builds, installs, finds, imports, or calls a package.
Start with the exact dependency declaration, import, capability
implementation, and first call an external host author would write. Show
both the default and an ordinary explicit customization. A field in
`naming` needs a distinct native consumer, such as a package manager,
language import, or build-system product selector. Use the spelling that
consumer accepts. Identify which omitted defaults derive from the Kio
`pkg` and verify that changing one field leaves independent dimensions
alone. A generated filename or private build key needs its own rationale
before it becomes a public option.

Use the native lookup scope to distinguish package-owned symbols. A factory
exported from the owning module can be called `create` and qualified or
aliased through the ordinary host import. Repeating the package identity in
every public name, or encoding a valid explicit name to make that repetition
injective, adds ceremony where the import already distinguishes the packages.
Require a real native collision or admission constraint before escaping a
readable name. Keep the shared historical allocation and private hygiene
checks at the scopes where they apply.

For a questionable native name, test the operation the host author needs:
install, import, load or call as applicable. Locate who controls the conflict
(the language, loader, package manager or consumer’s dependency graph).
Distinguish an unusable default from an explicit choice that works in a
supported configuration. Compare a readable default, a targeted error or
warning, and leaving resolution to the host. A warning needs a reliable
trigger and a useful action. Reuse an existing native name check when it
detects the same condition.
For explicitly configured dependency names, check that a consuming native
project can declare the dependency. Include a realistic invalid spelling and
a closely related valid one. Distinguish invalid dependency syntax from a
valid name that the consuming project must disambiguate.
Every backend's defaults must let a host author build, install or link,
import, and call the generated library on every platform that backend
supports, using its documented workflow. If a default name fails on even
one supported platform, derive one readable spelling that works across
them. The same target configuration must give the same public name wherever
Kio runs. Preserve a valid explicit choice and warn about a known conflict,
identifying the affected workflow or platform and the field the author can
change. Check a neighboring usable name as a control.

Trace the paths that coexist in the generated source tree, build output
and installed library. Include intermediate directories, support files and
native build outputs. Two directories with different spellings can merge
on a supported destination even when their files have different names.
Check a portable package through copying or unpacking when that operation
exposes a collision. If an explicit naming override collides with required
package contents, identify both paths and give a usable spelling.

Authors choose each target's `out` directory. These paths need to coexist
on the filesystem used for that build. The [build preflight](../../specs/package.md#build-target-files)
owns this check across selected targets.

For a new backend or a redesign of the public interface, independently
challenge the proposed host code while the design can still change. Compare
a natural alternative against the native constraint and revisit that choice
on the generated artifact. For a change to an existing workflow, test from
the point where its effects become visible. An installation or import change
needs an external client that selects the dependency and calls it. A change
confined to an exported signature can use the existing typed client that
exercises that signature. A source-tree compile can prove callability
but cannot prove distribution contents or installed import and type
resolution. Reuse an existing witness when it follows the same path. The
[family audit](../skills/audit-backend-family-conformance/SKILL.md#3-human-usable-host-facade)
owns the usability verdict and the
[coexistence audit](../skills/audit-package-coexistence/SKILL.md) owns the
two-live-artifact witness.

Package-owned names and runtime-support items remain beneath the per-package
namespace. Immutable, package-independent type declarations may share a
static-only support namespace under
[`specs/backends/README.md` § Shared static type declarations](../../specs/backends/README.md#shared-static-type-declarations).
Do not introduce adapter or identity machinery merely to duplicate those
declarations inside each package. Sharing must preserve independently generated
complete outputs, structural type identity, collision-safe resolution,
and distinct nominal owners; it never implies a common executable runtime or
registry.

Generated runtime/support namespaces, types and operations use unversioned
names, including host-facing codec and protocol names. Each host build uses
one coherent runtime/support implementation; do not encode runtime or support
schema versions in names to accommodate incompatible implementations together.
This rule does not prohibit release, cache or artifact-format versions, or
numeric names that identify arity or semantic identity rather than a version.

Fixed member spellings inside a package / module / crate remain qualified by
that namespace. The implementation has one home per concern:

- A public facade path preserves its semantic identity before target-language
  rendering: exact source module components and their boundaries, plus whether
  each selector denotes a nested module, type, or value. Preserve these
  semantic distinctions even where native lookup places different kinds in
  one namespace. Resolve actual native collisions through the shared
  historical allocator, with the host's escaping and name-equivalence rules;
  never choose winners by incidental declaration traversal order. Surviving
  entries retain their allocated names. Prefer readable host idioms and keep
  collision fallbacks usable by a human host author. Runtime host bindings likewise retain exact
  `(module path, leaf)` identity until the backend renders the published host
  key; neither emitters nor runners recover ownership by splitting a flattened
  string.
- [`kio-rs/src/backends/namespace.rs`](../../kio-rs/src/backends/namespace.rs)
  owns native default derivation and validation. Compare identifiers and
  coordinates under the relevant tool's rules, including reserved,
  normalized-equal, or unloadable names. Check the complete artifact path
  when a native tool requires a particular filename.
- [`BuildTarget`](../../kio-rs/src/build_target.rs) owns the target field
  catalog and configuration validation. Share the catalog with parsing and
  tooling. Build dispatch and output planning use the same effective native
  names for each selected target.
- Runtime-support content is a function of emitter version, documented
  representation-affecting target options, and namespace binding: the support
  file's namespace-bearing header line is substituted per package, everything
  below it stays byte-identical across packages built with those same options,
  and the file lives inside the package's namespace
  (`specs/backends/README.md` § Runtime-support library).
- The corpus harness passes each runner the source package name and code
  namespace override as applicable. Go and Haskell use their public native
  manifests for dependency names that a client needs in its build.
  Keep both inputs attached to the ordered artifact. The named protocol
  supplies all semantic host-interface data independently of artifact
  addressing.
  [`audit-runner-host-fidelity`](../skills/audit-runner-host-fidelity/SKILL.md)
  § 6 sweeps this boundary and hardcoded-name failures.

## Disciplines (canonical homes — don't restate, follow)

Backend work is governed by AGENTS.md § Universal rules and the audit suite. Before editing an emitter, know which rule bites:

- **Per-backend limitations: only genuine impossibilities, and mutual-cited.** A carve-out is admissible **only** when the host language fundamentally cannot express the spec — never as a way to defer fixable work. Almost no Kio feature is genuinely impossible: see the escape-hatch section below. When a shipping backend has such a caveat, it appears in **three** places — matching concrete-caveat banners in `specs/backends/<lang>.md` and `docs/hosts/<lang>.md`, plus the emitter code comment naming the detailed spec section. A new backend with a known caveat stops normal `add-backend` acceptance for a user decision instead of publishing a maturity label. Its required `Host API stability: evolving` field records compatibility policy and supplies no caveat or acceptance relief. AGENTS.md § Universal rules; swept by [`audit-spec-drift`](../skills/audit-spec-drift/SKILL.md) § 7 (both the citations *and* the per-carve-out discharge).
- **Semantic applicability governs propagation.** Classify reusable backend decisions, enumerate every applicable backend and distinct occurrence, and close the applicability/conformance/evidence ledger before claiming completion. § Decision record and propagation gate; swept by [`audit-backend-family-conformance`](../skills/audit-backend-family-conformance/SKILL.md) § Cross-backend decision propagation.
- **Family conformance.** A per-backend page departing from its declared family's shared idioms carries an explicit mutual-cited divergence in host realization while still implementing the full Kio contract. A family divergence cannot excuse an unsupported or degraded feature or serve as a per-backend limitation. [`specs/backends/README.md`](../../specs/backends/README.md) § Language families; swept by [`audit-backend-family-conformance`](../skills/audit-backend-family-conformance/SKILL.md). The per-backend page also follows the 9-section structure — [`audit-backends-shape`](../skills/audit-backends-shape/SKILL.md).
- **Spec-has-impl-doesn't is always a finding.** The emitter implements what the page documents. Swept by [`audit-spec-drift`](../skills/audit-spec-drift/SKILL.md) § 7.
- **Bugs surface; goldens demonstrate behavior, not workarounds.** When a backend can't build / run a golden the spec admits, fix the emitter — don't omit `target=<lang>` from the `build { ... }` block, don't add a `|| exit 0`-style guard, don't reshape the `.kio` source (extra annotations, monomorphization, alias scaffolding) to dodge an emitter gap. Failing goldens stay in place. AGENTS.md § Universal rules; swept by [`audit-corpus`](../skills/audit-corpus/SKILL.md) §§ 1–3.
- **No partial implementations.** A closed issue is fully fixed; a genuine slice is labeled and leaves the tracker open. AGENTS.md § Universal rules; swept by [`audit-partial-implementations`](../skills/audit-partial-implementations/SKILL.md) — § 6 is the emitter-specific one (a guard that narrows on a property of a spec-admitted shape and silently identity-passes the complement is a finding, not a limitation).
- **Generated bindings are outside the user-reachable namespace.** Package/module helpers, locals and parameters, backend type parameters, generated aliases or nominal owners, and identities introduced by imports follow [`ai/topics/implementation.md`](implementation.md) § Generated binding hygiene. Reserve an identity class outside legal Kio mappings where possible; otherwise allocate private implementation bindings from the complete seed for the actual host value, type, module, package, or other namespace and render every declaration and use from the same identity. Classify imports into the namespace they really populate; do not presume an independent import namespace. Public facade names use the shared [historical allocation policy](../../specs/backends/README.md#public-name-allocation), preserving surviving allocations while resolving new native collisions. Property labels and structural-shape keys used only for lookup are not bindings. Compare identities under the host's post-render equivalence, not raw strings; a counter or conventional prefix alone is not a proof. [`audit-generated-binder-hygiene`](../skills/audit-generated-binder-hygiene/SKILL.md) sweeps compiler and backend binding sites.
- **Protect references to host support code.** In a scope that admits user names, use an unambiguous path to a host library type, trait or helper. This includes bounds inserted when rendering an optional mode. Preserve supported user spellings.
- **IR family bias (informational).** An IR variant exercised by only one language family may have baked-in assumptions; [`audit-ir-family-coverage`](../skills/audit-ir-family-coverage/SKILL.md) reports per-family coverage so the shape can be refactored before more backends calcify it.

The `allow(dead_code)` carve-out for *emitted* package source (runtime helpers an emitted package may not exercise) is the one exception to the no-dead-code rule — see [`ai/topics/implementation.md`](implementation.md) § No `allow(dead_code)`.

## Generated-source compiler resource failures

Backend design reviews performance before a resource failure appears. Check
the asymptotic shape of package preparation and emission, whether one semantic
transaction is recomputed for sibling artifacts or selected targets, generated
source bytes/maximum line/nesting on a natural wide package, and wall time plus
peak RSS of the real host compiler. Compare a narrow control so fixed startup
cost is not mistaken for scaling. A portable structural assertion pins the
load-bearing bounded shape; machine-specific wall/RSS thresholds do not replace
that causal guard. This review is proportional and focused—ordinary changes do
not require a broad benchmark when they cannot affect these axes.

An OOM, swap storm, or extreme compile time in a host toolchain is codegen evidence before it is a request for a larger resource allowance. Isolate one generated compilation unit and record its wall time and peak RSS with the real host compiler; compare it with idiomatic host source of similar size, and inspect structural metrics such as line length, closure/IIFE count, and nesting depth. Compiler phase switches may attribute the cost, but they are diagnostic unless downstream hosts can use them without changing the delivered program's performance contract.

Concurrency gates, job caps, and scratch-directory redirects can keep a harness reliable while diagnosis proceeds. They do not establish that the emitted unit has a reasonable footprint. A resource-control change therefore states whether it is mitigation or root-cause correction; closing the issue requires a codegen-shape fix, a repeated per-unit measurement, and a portable regression proxy when peak-RSS gating itself would be machine-dependent. Reassess temporary caps after the corrected shape is measured.

## The escape hatch — completeness through the backend's last resort

A carve-out is "genuinely impossible" only when the host language has **no escape hatch**. Most host languages have one: Rust has `unsafe` and unchecked coercions; C / Go / Swift / Kotlin have FFI, casts, and `unsafe`-equivalents; dynamic backends erase types and sidestep the problem entirely. Where an escape hatch exists, almost no Kio feature is genuinely impossible to emit completely — the erased `Rc<dyn Any>` body *is* Rust's safe expression of erasure, and reaching for `unsafe` would be a regression from it.

So the default for any per-backend shortcoming is **fix it with the safe, idiomatic construct**. Prefer that solution *very strongly*. The escape hatch is a **true last resort**:

- Exhaust the safe / idiomatic path first (a richer IR shape, a better codegen template, an additional runtime helper). Erasing the whole body to the open universal (`Rc<dyn Any>`) carried HKT on a strict static host with no `unsafe` — the lesson is that the apparent wall is usually a representation choice or a missing helper, not a language limit.
- Any use of the escape hatch **must carry an informal proof of correctness** at the site — why the `unsafe` / cast / FFI shim upholds the invariant the safe path would have enforced (the erased value's true type, the layout assumption, the lifetime). An escape-hatch use without that proof is a finding, not a workaround.

A feature is genuinely impossible to emit completely **only** when the host language has no escape hatch at all — e.g. Elm, a pure language with no FFI and no `unsafe`. There, and essentially only there, a three-site caveat is the honest outcome. Everywhere else, "the safe path is hard" is not "impossible," and the burden of proof for documenting a limitation (per AGENTS.md § Universal rules) is correspondingly high.

## Boundaries

- **vs [`specs/backends/`](../../specs/backends/)** — that's the *contract* a host calls against: output layout, loading protocol, package API, host-record mapping, FFI type-mapping, the prepared right-spine walk / 3-step semantic keys / generic shell identity, and item naming. The spec says *what* the boundary must look like; this page and the emitter code are *how* a lowering achieves it. The 9-section per-backend page structure and the cross-cutting README live under [`ai/topics/specs.md`](specs.md) § What goes into a backend spec — don't duplicate any of that here. **Codegen internals that don't cross the FFI boundary stay out of the spec by rule.**
- **vs [`ai/topics/implementation.md`](implementation.md)** — that's the general kio-rs crate: the two binaries, the phase-polymorphic typer, feature gating, standard Rust tooling, the no-dead-code rule. Read it for everything before the `backends/` tail.
