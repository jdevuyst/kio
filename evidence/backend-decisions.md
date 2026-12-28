# Backend decision evidence

This file records backend design rationale and the evidence for its applicability
and conformance. The [specifications](../specs/backends/README.md) remain the
public contract; these records cannot authorize a contract change. Their
conformance conclusions depend on the stated signatures and consumer paths.

Each record retains its rationale, applicability, evidence anchors and limits.
Inherited records are not fresh validation. Any omitted source revision,
toolchain version or invocation remains unrecorded; it cannot be inferred from
the current checkout. Conclusions apply to the stated contract, occurrences and
evidence.

## Runtime checks and thread safety

The [target settings](../specs/package.md#per-target-keys) govern two different
host tasks. A host may want to diagnose bad data crossing a dynamic call
boundary. A Rust caller may need to move or share a handle across threads.
Neither choice changes which Kio declarations resolve, which branch runs, or
the order in which well-formed calls and callbacks run. Adding a declaration
cannot activate either setting.

| Hosts | Checking host calls | Moving and sharing handles |
| --- | --- | --- |
| JavaScript, TypeScript | The same JavaScript runtime accepts values from untyped callers even when TypeScript declarations exist. Both support `runtime_checks host_boundary`. | No Rust ownership or auto-trait bounds apply. |
| Python | Python callers can also pass values that violate the declared shapes. The same check applies. | No Rust ownership or auto-trait bounds apply. |
| Rust | The typed facade constrains arguments and results. It has no dynamic checking option. | `thread_safety local` retains local ownership. `send_sync` changes storage and requires both traits throughout the captured environment. |
| Go, Haskell, Java, Swift | These hosts expose typed facades. They do not implement the dynamic call observation protocol. | Each host has its own rules for sharing state. None uses Rust’s ownership and auto-trait contract. |

The [checked-call contract](../specs/backends/README.md#checked-host-calls)
covers exports, imports, nominal operations, callbacks and re-entry. Ordinary
calls omit the observation machinery. Checking just the initial arguments
would miss changes to active values and errors in a returned callback.
The `active_host_checks` clients under `test-data/emissions/{js,ts,python}/`
exercise the enabled mode. The `runtime_checks_select_only_dynamic_runtimes_and_survive_artifact_reuse`
test in [build_cli.rs](../kio-rs/tests/build_cli.rs) changes the setting in a
warm cache and rejects the option on other targets.

The [Rust contract](../specs/backends/rust.md#thread-safety) keeps calls
synchronous in both modes. Atomic reference counting alone cannot make a
captured value safe to share. The [Rust emitter](../kio-rs/src/backends/rust/thread_safety.rs)
adds bounds on the host, stored values and callables. The
[host client](../test-data/emissions/rust/shared_host_context/host/src/main.rs)
checks host identity and escaped callbacks in both modes. It also compiles
with user names that could shadow the storage wrappers and traits. Rust’s
compiler checks the resulting bounds. These witnesses do not establish
thread safety for arbitrary host code.

[BuildTarget](../kio-rs/src/build_target.rs) selects fields by backend.
Kio′ has no host interface for either option. The two questions are
independent. A type system can enforce the types at a call boundary
without making a callback safe to share across threads.

## Host-language constraints and reconsideration

Some generated interfaces require an extra step because of a constraint
in the host language. The comparisons below explain which constraints
apply to the supported language versions, which alternatives were tried
and what would make a simpler interface possible.

### Haskell deprecation warnings in generated modules

A removed host method may still take a retired type. An older host
can implement the method, so its signature has to name that type.
GHC warns when a module uses a deprecated type from another module,
even in the signature of a deprecated method. With
`-Werror=deprecations`, the library itself can fail to compile before
GHC reaches the application.

For `ghc9_10`, Kio keeps the public deprecation notices and adds
`{-# OPTIONS_GHC -Wno-deprecations #-}` only to generated modules
that need to refer to a retired type. This silences every deprecation
in each such module. The [GHC 9.10.3](https://downloads.haskell.org/ghc/9.10.3/docs/users_guide/exts/pragmas.html#warning-and-deprecated-pragmas)
and [9.14.2](https://downloads.haskell.org/ghc/9.14.2/docs/users_guide/exts/pragmas.html#warning-and-deprecated-pragmas)
manuals describe the same restriction on `DEPRECATED`. It has no
custom warning category. A way to exempt individual references
would let Kio narrow the suppression.

The [host type example](../test-data/emissions/haskell/deprecated_host_type_compatibility)
compiles the generated library and a current client with deprecations
treated as errors. The older client names the retired class, associated
type and input alias and calls the old method. GHC must warn about all four.
The [nominal type example](../test-data/emissions/haskell/history_nominal_row)
checks the same library build when the package defines the type. It also
checks that GHC warns about the old owner’s `Types` class.

### Rust: the never type in public facades

Rust 1.85 allowed `!` as a return type but did not allow it in generic
arguments or associated types. The earlier baseline therefore used
`std::convert::Infallible` for Kio's bottom type. Rust 1.100 stabilized
[`!` in all type positions](https://blog.rust-lang.org/2026/11/12/Rust-1.100.0/)
and made `Infallible` an alias for it. The `v1_100` baseline uses `!`
directly; Rust 1.100 is the minimum for generated code. The compiler's
internal serializable phase witness remains a separate local type because
the pinned Serde exposes its implementations for `!` only behind an
unstable feature.

### Swift: module-qualified names under shadowing

- **Baseline constraint:** Swift 6.0's ordinary module qualification can be
  shadowed by a same-named type. A nested namespace can therefore capture a
  generated reference to a top-level type. Swift also rejects an internal
  type alias in a public method signature.
- **Upstream evidence:** [SE-0491](https://github.com/swiftlang/swift-evolution/blob/main/proposals/0491-module-selectors.md)
  introduces `Module::name` to disambiguate this lookup and records its
  implementation in Swift 6.3. Native checks confirm that Swift 6.0.3 rejects
  the syntax and Swift 6.4 accepts it, including when the module and a type
  share a name.
- **Review outcome:** Kio replaced its Swift 6.0 baseline with 6.3 and emits
  module selectors where lexical shadowing matters. A host imports its chosen
  module (for example, `Greeter`) and names the handle `Greeter.Package<H>`.
  The [module-name collision case](../test-data/emissions/swift/ffi_alias_module_name)
  checks generated code with an actual Swift consumer.

### Swift compiler and SDK compatibility

The supported generation is `v6_4`. With the macOS 27.2 SDK, Swift
6.3.3 rejects `-target-arch-variant` when reading the Foundation module
interface. A host using `FileHandle.standardError.write(Data(bytes))`
fails before calling any generated code. Swift 6.4 compiles and runs
that host with the same SDK. The generated module still uses only the
standard library.

[Swift 6.4](https://www.swift.org/blog/swift-6.4-released/) retains
module selectors. The baseline change leaves the public package type,
host protocol, callback types and visibility unchanged. The row constraints
below concern type identity and generic requirements. The compiler change
alone gives no reason to change their representation or add a runtime shim.

### Swift row fields and generic containers

Swift 6.3 supports named tuple fields. Their labels belong to the tuple
type. A concrete row presented as a flat, labelled tuple and the same row
assembled by substituting two generic product operands can therefore have
different Swift types. A host may store either in an opaque container and
supply no operation for converting its contents. See the
[Swift tuple type rules](https://github.com/swiftlang/swift-book/blob/main/TSPL.docc/ReferenceManual/Types.md#tuple-type).

Kio gives the row a source-named alias and named operations on its shared
product representation. A caller can write `Api.Contact(name: name, email: email)`
and read `contact.email`. The [named row client](../test-data/emissions/swift/named_product_rows)
also passes the row through concrete and generic signatures and checks the
identity of the original host storage. A different representation must admit
those same calls and preserve each field’s construction and projection
permissions. Tuple destructuring in a direct call alone covers only one use.

For positional results, the [Swift product interface](../specs/backends/swift.md#structural-and-nominal-types)
offers `asTuple3()` and `init(tuple:)` on the same product. A flat Swift
tuple returned directly would change the type of a box created by a generic
caller. For instance, `A & T` with `T = B & C` must fit the same box as
`A & B & C`. Swift distinguishes `(A, (B, C))` from `(A, B, C)` even
inside that box.

The width matters at the point of use. With a single overloaded
`asTuple()`, Swift 6.4 accepted a three-variable binding but inferred the
binary pair for `let fields = value.asTuple()`. Without the pair overload,
adding a four-field overload changed the inferred third component from the
remaining pair to its first field.
The [consumer](../test-data/emissions/swift/application_carrier_visibility/host/driver.swift)
checks both widths on the same product type and exercises generic tails,
left nesting and callbacks. The [sealed row client](../test-data/emissions/swift/named_product_row_history/host/driver.swift)
checks names shared with the binary fields and a later tuple method.
An implicit width would have to preserve the inferred type of an
unannotated binding when the package gains another result width.

### Swift: generic signature solving for wide rows

Swift 6.3.2 rejected generated row operations whose generic signatures
described a long chain of associated-type constraints. The
[Swift requirement solver](https://github.com/swiftlang/swift/blob/swift-6.3.2-RELEASE/lib/AST/RequirementMachine/RequirementMachine.cpp#L445-L510)
bounds rewrite completion. The failure concerns the generated constraints,
with no fixed Kio field-count limit implied.

Kio constrains a wide initializer to the exact product and composes typed
tail projections for distant accessors. The
[wide named row client](../test-data/emissions/swift/wide_named_product_row)
compiles with normal Swift settings, constructs the row with named arguments,
and reads its distant fields. A simpler representation would have to
compile the same clients with the default compiler settings and preserve
the exact product and field access permissions. The same clients provide
a basis for comparing compilation costs.

### Java row views and generic containers

On Java 21, declaring a separate class for each row and using that class
as its boundary type would give a host different type arguments for the
named row and the same product expressed generically. Even a subtype
relationship between those two types would not make one instantiation of
an invariant host container substitutable for the other. See
[JLS §4.10](https://docs.oracle.com/javase/specs/jls/se21/html/jls-4.html#jls-4.10).

The named factory produces the generic product value, and the named view
reads its fields. The [named row client](../test-data/emissions/java/named_product_rows)
checks both operations and passes the same boxed product through Kio.
The [opaque substitution client](../test-data/emissions/java/opaque_structural_substitution)
recovers values placed in host-owned storage through concrete and generic calls.
A native alternative must support the caller’s field names, preserve
visibility and keep those generic signatures composable.

The [positional client](../test-data/emissions/java/host_constructor_substitution/host/Substitution.java)
passes the original product to `Product.asTuple3`. Its parameter type
proves that the second component of the binary product is another product.
An instance method on every `Product<L, R>` would lack that evidence when
`R` is unconstrained. The explicit width keeps a product-valued final
component together, including under generic substitution.

### Java: method descriptor parameter limits

[JVMS 21 § 4.3.3](https://docs.oracle.com/javase/specs/jvms/se21/html/jvms-4.html#jvms-4.3.3)
limits a method descriptor to 255 parameter units. An instance or interface
receiver consumes one unit, and primitive `long` and `double` each consume
two. This distinction determines when the generated instance methods and
static row factories require a grouped argument.

Kio uses a structural argument for over-limit instance signatures. An
over-limit static row factory groups its final inputs into the canonical
product tail. Positional factories share the overload with 255 arguments
when more fields would erase to the same signature. The tuple view's
record constructor reserves a receiver slot and groups the suffix after
253 fields once that limit is exceeded. Every field remains readable. The
[wide Java row client](../test-data/emissions/java/wide_named_product_row)
constructs the row with the grouped tail and reads later fields. A change to
these layouts must fit ordinary supported JVM descriptors and preserve the
source parameter partition and field operations. The descriptor limit
remains part of the JVM format.

### Go: generic methods and polymorphic host callbacks

- **Baseline constraint:** Go 1.26 cannot declare methods with their own type
  parameters. Generic package functions express those calls, with the package
  instance passed explicitly when required. This explains the function-based
  interface; it is not a restriction of every Go release.
- **Reconsideration evidence:** [Go 1.27's release notes](https://go.dev/doc/go1.27)
  document generic concrete methods. The
  [Go team's explanation](https://go.dev/blog/generic-methods) distinguishes
  organizing generic operations as methods from implementing interfaces.
  Kio replaced its Go 1.26 baseline with 1.27. Generic exported methods now
  use the same package receiver as other exported methods.
- **Remaining constraint:** Go 1.27 interface methods still cannot declare
  type parameters or be implemented by generic methods. Generic export methods
  therefore do not by themselves provide a native polymorphic host callback
  interface. Its representation requires separate semantic and native-runtime
  validation; a successful generic identity call cannot establish it.
- **Review outcome:** The [generic callback case](../test-data/emissions/go/generic_callback_box)
  and its [named-product counterpart](../test-data/emissions/go/generic_named_callback_box)
  exercise native export calls and host callback delivery. A native
  interface for the polymorphic callback would require Go to admit
  generic methods in interface method sets.

## Facade topology and execution provenance

The governing authority is the public contract in
[`specs/backends/README.md`](../specs/backends/README.md): function-type FFI
canonicalization fixes callable stages, and § Deprecated host items already
makes a removal re-emit codegen-only and unreachable from package code. The
facade-topology heading names that combined invariant; it does not change what
host or package code may call.

The semantic predicate is any live host function, exported function, or
public-newtype-member boundary site, plus a removed host function whose frozen
boundary declarations a backend preserves for source stability. The exact
current or frozen signature owns the semantic stages and dependency closure;
only a live site owns package execution authority. TypeScript can keep
a removed function as an optional deprecated property with no generated body.
Java, Rust and Swift can keep a deprecated method whose default traps when
called. In Haskell, demanding the default raises an error. In each case a
current host can omit the method, and the package never calls it. Reconstructing either
fact from generated spelling was rejected because it conflates presentation
with semantic identity. This is
open-world: adding an unrelated declaration cannot alter an existing site's
scheme, provenance, or dependencies. It also preserves evaluation because only
the exact live scheme can contribute executable stages.

The propagation ledger separates live callable sites from the retained-removal
occurrence because only the latter varies by backend. The live rows use two
all-backend workflows:
[`ffi_host_poly_function_newtype_roundtrip`](../test-data/goldens/00_success/ffi_host_poly_function_newtype_roundtrip/)
executes a host callback, a public polymorphic-newtype value in both directions,
and a package export, while
[`ffi_newtype_visibility_facade`](../test-data/goldens/00_success/ffi_newtype_visibility_facade/)
exercises host-facing public-newtype-member sites across the visibility
combinations.

| Backend | Occurrence | Applicability | Conformance | Evidence |
| --- | --- | --- | --- | --- |
| JS | live callable sites | applies | conforms — current declarations build the facade and host dispatch | complete workflow — both shared all-backend facade workflows |
| JS | lookup and dispatch of a removed host function | current functions only | the factory never reads or calls the old property | [Removed method](../test-data/emissions/js/deprecated_host_fn_removal/) checks that the old property is absent and the current one remains. |
| JS | tuple width of at least three used only by a retained signature | applies | both tuple helpers carry `@deprecated`. A live use keeps them current. | [Tuple helpers](../test-data/emissions/ts/deprecated_host_fn_shape/) checks `asTuple3` and `fromTuple3` in the JS module and its TypeScript declarations. |
| TypeScript | live callable sites | applies | conforms — the `.d.ts` and shared JS runtime use the current interface | complete workflow — both shared all-backend workflows through the typed facade |
| TypeScript | retained removed host function | applies | conforms with the published incompatible-epoch source-edit caveat — the `.d.ts` keeps each representable exact callable as an optional deprecated property with a visibly deprecated transitive type closure; incompatible same-identity epochs are omitted, while the shared JS runtime stays current-only | complete workflow — [`deprecated_host_fn_source_compatibility`](../test-data/emissions/ts/deprecated_host_fn_source_compatibility/) type-checks unchanged and current-only hosts under `--strict`; [`deprecated_host_fn_shape`](../test-data/emissions/ts/deprecated_host_fn_shape/) checks markers, optionality, transitive support, and runtime inertness; the shared incompatible-epoch witness checks complete root and closure omission |
| Python | live callable sites | applies | conforms — current declarations build namespace entries and validation | complete workflow — both shared all-backend facade workflows |
| Python | history-only host declarations | applies | conforms — Python 3.10 stdlib cannot mark a retained stub declaration deprecated, so both the `.pyi` stub package and `.py` omit the complete history-only closure and current-host validation remains live-only | complete causal workflow — the mixed live/retained unit rejects leaked roots, adapters, carriers, and generic propagation; the sealed-history build test proves a valid history shares the live-only cache while malformed history is still rejected; [`deprecated_host_fn_shape`](../test-data/emissions/python/deprecated_host_fn_shape/) checks both artifacts and [`deprecated_host_fn_live_only`](../test-data/emissions/python/deprecated_host_fn_live_only/) executes a current host |
| Java | live callable sites | applies | conforms — live descriptor methods build the interpreter adapter | complete workflow — both shared all-backend facade workflows |
| Java | retained removed host function and dependencies | applies | conforms with the published source-edit caveats — deprecated throwing defaults and each emitted deprecated transitive dependency remain source-only; removed host roots leave package generics, dependent retained signatures use a deprecated declaration-owned carrier, incompatible epochs omit affected methods/types, and the interpreter adapter stays live-only | complete workflow — focused units cover support, live dominance, deprecated transitive members and current-host optionality; [`deprecated_host_fn_source_compatibility`](../test-data/emissions/java/deprecated_host_fn_source_compatibility/) compiles unchanged and live-only external hosts and runs both through the live export |
| Rust | live callable sites | applies | conforms — live descriptor methods supply package host calls | complete workflow — both shared all-backend facade workflows |
| Rust | retained removed host function and dependencies | applies | conforms when the frozen signature is nameable — the trait default and transitive support are deprecated and inert; a removed associated host type, an incompatible declaration epoch, and every dependent retained surface are omitted under the published source-edit caveats | complete workflow — [`deprecated_host_fn_shape`](../test-data/emissions/rust/deprecated_host_fn_shape/) checks the durable declaration and markers; [`deprecated_host_fn_source_compatibility`](../test-data/emissions/rust/deprecated_host_fn_source_compatibility/) compiles unchanged and live-only hosts and runs both through the live export; focused units check live dominance and dependent omission |
| Go | live callable sites | applies | conforms — the live origin owns bounded converter capabilities | complete workflow — both shared all-backend facade workflows; [`facade_generic_shell_reuse`](../test-data/emissions/go/facade_generic_shell_reuse/) compiles and runs the same host against baseline and unrelated-declaration builds |
| Go | retained removed host function and dependencies | applies | conforms with the published source-edit caveats — every representable retained-only alias, shell, carrier, and constructor has a standard deprecation directive and exposes no live capability; removed host roots leave package generics, and incompatible epochs omit affected roots/types | complete workflow — [`deprecated_host_fn_source_compatibility`](../test-data/emissions/go/deprecated_host_fn_source_compatibility/) compiles unchanged and live-only hosts, runs both through the live export, and checks retained aliases; [`deprecated_host_fn_shape`](../test-data/emissions/go/deprecated_host_fn_shape/) checks markers and absence of the removed method; focused units check live dominance and current-host selection |
| Swift | live callable sites | applies | conforms — the current protocol supplies package dispatch | complete workflow — both shared all-backend facade workflows |
| Swift | retained removed host function and dependencies | applies | conforms with the published incompatible-epoch source-edit caveat — every representable protocol requirement has a deprecated trapping default, removed host types have deprecated concrete defaults, every emitted transitive declaration is deprecated, incompatible epochs omit affected roots/types, and adapters/dispatch remain live-only | complete workflow — focused emitter units and [`deprecated_host_fn_type_compatibility`](../test-data/emissions/swift/deprecated_host_fn_type_compatibility/) check old/current host compilation, markers, defaults, live dominance, and runtime inertness. [`retained_product_alias_history`](../test-data/emissions/swift/retained_product_alias_history/) checks native warnings for retired tuple and named operations alongside a warning-free current caller |
| Haskell | live callable sites | applies | conforms — the package calls live methods of the owner classes | complete workflow — both shared all-backend facade workflows |
| Haskell | removed host function and retained host type | applies | representable removed methods and families are deprecated and have defaults. GHC also warns on classes and views used only for removed declarations. | [Grouped arguments](../test-data/emissions/haskell/head_domain_views/) distinguishes a retired pattern from a live class. [Associated types](../test-data/emissions/haskell/deprecated_host_type_compatibility/) checks a current instance and a retired class. [Reintroduction](../test-data/emissions/haskell/history_host_view_reintroduction/) treats warnings on a restored view as errors. |

Normative policy lives in the shared facade-topology and deprecated-item
headings; each backend page references them and records only its host
realization. Shared preparation lives in `boundary_facade`; legacy emitters may
prove the same law through their existing descriptor and conversion paths.
The focused shared `retained_roots_omit_incompatible_same_name_newtype_epochs`
witness constructs two incompatible frozen payload declarations at one exact
identity and proves that both retained roots and their carrier/shell closure
are omitted before any backend can render an inexact compatibility surface.
