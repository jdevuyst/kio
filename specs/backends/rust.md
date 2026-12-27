# Rust backend

**Host API stability:** `evolving`

Status policy: [`README.md` § Host API stability](README.md#host-api-stability).

**Family:** `erased-static` (see [`README.md` § Language families](README.md#language-families)).

> **Known host-source compatibility caveat.** Removing a bridged `host type`
> requires an existing host to delete the stale associated-type entry from its
> host-trait `impl`. See
> [§ Host-type removal is not source-stable on Rust](#host-type-removal-is-not-source-stable-on-rust).
> When retained signatures require incompatible epochs of one exact nominal
> declaration, Rust also omits the affected trait methods and type closure;
> existing host source must delete or rewrite those trait items and generated
> type references. See
> [§ Incompatible retained declaration epochs are not source-stable on Rust](#incompatible-retained-declaration-epochs-are-not-source-stable-on-rust).

The `"rust"` build target ([`specs/package.md` § Build target
files](../package.md#build-target-files)) emits a Rust crate. This
page describes the surface a Rust host calls against.

## Language version

The generation baseline is `v1_100`; see
[baseline selection](../package.md#per-target-keys).

Emitted code targets **Rust 2024 edition** (Rust 1.100+). Kio's bottom type uses
the native never type `!`.

All other constructs use stable Rust: tuple structs, generic type parameters,
associated types, sealed trait emulation via a private supertrait, and derived
or explicit `Clone` / `PartialEq` implementations. The facade does not depend
on generic associated-type equality for higher-kinded application.

## Output layout

Source mode omits `Cargo.toml`. The host supplies a library crate with
`src/lib.rs` as its root and selects the crate name at compilation.
Keep the generated modules in that crate to preserve crate visibility.

The following layout describes the default [package mode](../package.md#per-target-keys).

For a package named `<pkg>` whose `<pkg>.pkg.kio` carries a build block

```kio
build {
  cache "out/.kio-cache/";

  target rust {
    out "out/rust/";
  }
}
```

`kio build rust` writes a self-contained Cargo crate under the
`out` directory:

- `Cargo.toml` declares the local Cargo package and its library crate,
  with `edition = "2024"`, `rust-version = "1.100"`, and zero external dependencies.
- `src/lib.rs` — the package's invocable surface. A single
  `pub fn create<H: host::Host>(host: H) -> Package<H>`
  factory returns the root handle. That handle exposes one field per bridged
  top-level module, and each `export` entry is a method on its generated module
  namespace handle. Packages with callable exports expose their receiver types
  through the public `exports` module.
- `src/shapes.rs` — the public representation-witness algebra and the exact
  facade values it names: sealed `KioType` markers, `KioNative<T>`, opaque
  `KioStoredValue` / typed `KioValue<A>`, canonical `KioProduct` / `KioSum`
  markers and `Product` / `Sum` facade values, `KioFn1` callback descriptors, and the `KioTypeConstructorN::Apply` relation. Products and sums use the canonical right-nested facade
  directly; Rust emits no second semantic-keyed structural wrapper. Nominal
  declarations live under
  `shapes::nominal::<declaring module path>::<TypeName>`. Both mappings are
  deterministic and independent.
- `src/host.rs` — module-owned `Host` traits and the automatically implemented
  `host::Host` aggregate (see [§ Host record contract](#host-record-contract)).
- `src/ffi.rs` — a generated convenience module naming each non-Unit,
  nameable Rust type at a host-`fn` / `export`-`fn` boundary slot via a type alias
  (reached as `crate::ffi::env::<source module>::<member>::<slot>` /
  `crate::ffi::exp::<source module>::<member>::<slot>`). The alias expands to the canonical
  facade and introduces no new boundary type or host-trait constraint. Unit
  carries no shape and therefore has no alias. The complete slot grammar is
  described in [§ Higher-rank value parameters](#higher-rank-value-parameters). Like
  `src/__kio_runtime.rs`, this file is
  overwritten on every build; host code may use these aliases when a stable
  per-member spelling is more convenient than the underlying facade path.
- `src/__kio_runtime.rs` — the private module that implements the opaque
  token publicly available as `shapes::KioStoredValue`. Its raw default
  `Rc<dyn Any>` operations, or `Arc<dyn Any + Send + Sync>` operations under
  the thread-safe build option, remain crate-private. Public code crosses
  through a generated `KioType` conversion, `KioValue<A>`, a declaration-owned
  constructor witness, or a generated host carrier. The file is **not
  user-modifiable** — the emitter overwrites it on every build,
  and its content is the same byte-for-byte across packages built in the same
  thread-safety mode.

In the [target's naming block](../package.md#per-target-keys), `package`
sets Cargo's `[package].name` and `crate` sets `[lib].name`. Each defaults
from Kio `pkg`. A default crate name that collides with a Rust keyword takes
a trailing underscore. For example, `pkg match` gives `match_::create(host)`
while keeping the Cargo package name `match`.
The default crate name for `pkg std` is `std_` so Cargo clients retain their
standard-library prelude. The Cargo package name remains `std`. Explicitly
choosing `crate "std"` preserves that crate name and produces a build warning.
An explicit crate name matches `[A-Za-z_][A-Za-z0-9_]*`, contains a letter
or digit, and is distinct from a Rust keyword. A Cargo package name starts
with an ASCII letter or underscore. Its remaining characters can be ASCII
letters, digits, underscores, or hyphens. For example, a target for
`pkg my_kiopkg` can set `naming { package "acme-my-kiopkg" }` and a host
still calls `my_kiopkg::create(host)`.

The crate exports the `Package<H>` handle and the `create` factory.
The aggregate trait is `host::Host`. A declaring module's trait keeps
its source path, such as `host::app::Host`. The `host`, `shapes`, `ffi`,
and `exports` modules are public, and `__kio_runtime` is private.

The emitted crate compiles with `cargo build` from inside the
output directory; it has no external `[dependencies]` beyond the
standard library. The runtime-support file `src/__kio_runtime.rs`
is internal to the emitted crate — it is not a separate dependency
the host installs.

### Native documentation

[Retained boundary documentation](README.md#doc-comments-on-the-emitted-surface) is emitted as
Rustdoc `///` comments on exported methods, live host-trait methods and
associated types, parameterized host-type carriers, and public newtype carriers.
Authored prose precedes any synthesized declaration notes in the same doc block.
Code examples are rendered as non-executable text blocks: Kio documentation does
not introduce Rust doctests or additional host obligations. Line endings are
framed so authored text remains inside the comment. Explicit links retain their
labels and destinations without requesting Rust symbol lookup.

Crate documentation directs the caller to `create`. Its Rustdoc lists the
live module traits to implement on one host type, including modules with
only associated types, or shows `create(())` when the list is empty.
The aggregate `host::Host` identifies its automatic implementation.
Product documentation describes owned and borrowed tuple conversion.
Methods returning a product of three or more fields identify the tuple
width for the caller or host implementer.

### Thread safety

By default the emitted crate uses a **single-threaded** value
representation: `KioStoredValue` owns an `Rc`-backed erased token, callable and
existential carriers use that token, the host trait is bounded `Clone +
'static`, host storage types are `Clone + PartialEq + 'static` plus any
role-specific `From<primitive>` bound, and generic value types satisfy
`Clone + 'static` directly or through a `KioType` marker's `Facade`.
A local package handle and callbacks that capture it stay on one thread.
The package can omit `thread_safety` or write `thread_safety local`.
Formatting preserves the choice to omit or spell out the field.

[`thread_safety send_sync`](../package.md#per-target-keys) allows the host
to move or share package handles and callbacks across threads. Cloning a
handle or keeping a callback can leave several callers with access to the
same host instance. Both `Send` and `Sync` are therefore required.

- `KioStoredValue` uses `Arc<dyn Any + Send + Sync>` rather than
  `Rc<dyn Any>`, and `KioFnN::new` requires a `Send + Sync` closure;
- the host trait header becomes `host::Host: Clone + Send + Sync +
  'static`, associated types `Clone + PartialEq + Send + Sync +
  'static` plus any unchanged `From<primitive>` bound, and both direct
  generic value types and `KioType` facades satisfy
  `Clone + Send + Sync + 'static`;
- marker-directed storage conversions and generated host carriers retain the
  same public shapes with the matching thread-safe bounds.

Rust checks these bounds on the host implementation, its associated
types and the values that closures capture. Both modes preserve the
original host instance when a handle is cloned or a callback outlives
the handle. Calls run synchronously on the calling thread and can
re-enter the package.

## Loading the package

A host that wants to call into the package performs three steps
in order.

### 1. Add the crate as a dependency

Use a path dependency in the host’s `Cargo.toml`.

```toml
[dependencies]
my_kiopkg = { path = "./out/rust" }
```

The generated manifest sets `publish = false`. For a private registry,
supply your own packaging and version for the generated source.

When two targets build the same Kio package for one Cargo client, give
them distinct Cargo package names and library crate names. Cargo records
each local package by name and version in the lockfile. Both generated
manifests use version `0.0.0`, so changing only the crate name or aliasing
the dependency leaves a collision. For example, keep the first target’s
defaults and set `naming { crate "replica"; package "my-kiopkg-replica" }`
on the second. Add `my-kiopkg-replica` as the second path dependency and
call `replica::create(host)` in Rust.

### 2. Implement the host interface

Each bridged module with host declarations has its own trait at
`my_kiopkg::host::<module path>::Host`. Implement each live owner trait on the
same host context. The generated `host::Host` aggregate is automatically
implemented when all live owner traits are present.

```rust
use my_kiopkg::host::app;

#[derive(Clone)]
struct MyHost;

impl app::Host for MyHost {
    type String = String;

    fn print(&self, s: Self::String) {
        print!("{s}");
    }
}
```

### 3. Instantiate and invoke

```rust
let pkg = my_kiopkg::create(MyHost);
pkg.app.main.main();
```

`create` returns a `Package<MyHost>` whose surface mirrors the
bridged exports under their module namespace: an export `main` from module
`app/main` is reached as `pkg.app.main.main()`. The host is moved into
the package; the package owns the host for its lifetime.

## Host record contract

The host record is described by module-owned `Host` traits in `src/host.rs`,
rendered from the backend-agnostic host-trait descriptor (see
[`README.md` § 8 Host-trait descriptor](README.md#8-host-trait-descriptor)).
Each live owner trait declares one associated entry per `host type` and one
required method per `host fn` in that module. Nullary declarations select their
exact facade type; parameterized declarations select invariant storage.
Methods use their source value name, and associated entries use the source type
name. Module paths keep owners distinct: `data_api.do_work` belongs to
`host::data_api::Host`, while `data/api.do_work` belongs to
`host::data::api::Host`.

The aggregate `host::Host` requires every live owner trait and is implemented
automatically. It retains `Clone + 'static` even with no live owners.
Retained-only owners remain available without adding a bound to the aggregate.
A history-only owner trait and a module path used only by retained declarations
are deprecated; a live declaration keeps its owner and ancestor paths live.
Cross-owner type references use fully qualified associated projections.

Every nullary `host type` surfaces as its own associated type. For `host type Text role(str);` in `app` the owner trait contains
`type Text: Clone + PartialEq + 'static + From<String>;`. A role is a
capability, not a representation choice: `role(i32)` requires the selected
type to implement `From<i32>`, `role(bool)` requires `From<bool>`, and
`role(str)` requires `From<String>`. Role-bearing host types are nullary. The
backend emits neither custom conversion methods nor `AsRef` bounds, and it
does not specialize a role type to the corresponding Rust primitive.

A `role(str)` type has one canonical facade: the selected associated type by
value. Direct parameters, returns, structural slots, stored values, generic
substitutions, and callable legs all use `<Self as crate::host::app::Host>::String`, never
`&<Self as crate::host::app::Host>::String`. This is required by the `KioType::Facade` equation: one
Kio type cannot change Rust representation according to occurrence.

The host may borrow that owned value inside its method implementation or write
its own local adapter around the generated method. No borrowing wrapper is
part of the generated Kio ABI.

The trait's current obligations are exactly the live declarations selected by
the package bridge — one exact facade type per nullary `host type`, one exact
`Storage` type per parameterized host declaration, no per-role conversion
methods, and no ambient runtime. Representable retained methods may also appear
as optional deprecated defaults under the next section; they never become a
current host obligation.

## Deprecated host items

This section instantiates the cross-backend removal-side idiom in
[`README.md` § Deprecated host items](README.md#deprecated-host-items) for
Rust, and the Rust backend's source-stability limitation that idiom permits.

Removing a `host fn` from a bridged module is a compatible env-side change at
the language level (see
[`../versioning.md` § The compatibility
relation](../versioning.md#the-compatibility-relation)): the package no longer
requires it, so the package still loads against an existing host. But the
regenerated host trait no longer declares the method, while the host's
hand-written `impl host::app::Host` still defines it — an orphan method, a Rust
compile error (E0407). To keep the host's source compiling across the removal,
the Rust backend **re-emits the removed `host fn` as a `#[deprecated]` trait
method with a diverging default body**, its signature recovered from the
changelog history (the item's introducing `add` / `modify` block — see
[`../versioning.md` § Deprecated host
items](../versioning.md#deprecated-host-items)):

```rust
pub trait Host: Clone + 'static {
    // … live methods …

    #[deprecated(note = "host fn `log` removed at v(3)")]
    fn log(&self, s: <Self as crate::host::app::Host>::String) -> <Self as crate::host::app::Host>::I32 {
        unimplemented!("host fn `log` removed at v(3)")
    }
}
```

The default body **diverges** (`unimplemented!`) rather than returning a value:
a non-`()` return type has no value the package can synthesize — only the host
can produce, say, a `Widget` or a sum — so a synthesized non-diverging default
is not generally possible. The diverging default is used **uniformly**, even
for a `()`-returning fn that could take an empty body, so the deprecation trap
is consistent regardless of return type. This is safe: the package no longer
*calls* the removed fn, so the default body is unreachable from package code. A
new host that never overrode the method inherits the trap but never hits it; an
existing host's `impl` still provides the method and overrides the default
unchanged. The panic is a contract-panic in generated glue — the host's
obligation — not a runtime hazard, and is the deliberate form: a
believed-unreachable internal contract violation panics rather than
returning a recoverable error.

The deprecated trait method remains callable by host source, but it is not a
live package capability. Under [`README.md` § Facade topology and execution
provenance](README.md#facade-topology-and-execution-provenance), its frozen
signature may retain trait and shape declarations while no live host binding
or package call path refers to the method. A public nominal newtype mentioned
only by that frozen signature likewise keeps its exact declaration-owned
carrier and any type-constructor marker needed to name an application in the
signature. Retained parameterized-host applications keep their generated
marker/carrier closure only while the declaration's storage entry remains
live and nameable. Retention alone never restores a newtype's constructor or
projector methods or imposes a removed storage choice on a current host.

Rust can retain the optional method only while its complete frozen signature
is nameable without a removed host associated type. If it depends on a removed
`host type`, the backend omits that deprecated method too: restoring the
associated type would make history mandatory for every new host, while a free
alias cannot stand in for `Self::Assoc`. An old host then deletes both the
stale associated-type definition and any stale method override. History-only
support declarations that remain nameable are `#[deprecated]`; a support
identity also reached by live code stays live and nondeprecated.

The deprecation window — how many sealed generations the Rust backend keeps
re-emitting a removed `host fn` — is emitter policy read from the changelog
history, per the cross-backend idiom.

### Host-type removal is not source-stable on Rust

Removing a `host type` is **a genuine Rust source-stability limitation, not a
zero-touch change.** Every host type contributes a host-trait associated
entry: its exact facade type when nullary, or its invariant `Storage` type when
parameterized (see [§ FFI surface](#ffi-surface)).

A nullary `host type Foo;` emits as `type Foo: …;` in its owner trait; a
parameterized `host type D[A];` emits its storage entry as `type D: …;`. When either declaration
is removed, no retained method is emitted if its frozen signature still needs
that associated entry; this spares a *new* host from declaring history. But the
*existing* host's implementation of the owner trait still contains
`type Foo = …;` for an associated type the trait no longer declares —
which is itself a Rust compile error (E0437, the orphan-associated-type
direction). The host must delete that `type … = …;` line by hand. Rust has no
stable `associated_type_defaults` that would let the trait retain a defaulted
associated type and keep the host's declaration valid, so there is no
source-stable re-emit for this case.

This is a genuine limitation of the Rust language, not deferred work: no escape
hatch (a defaulted associated type, a hidden shim) keeps a removed associated
type valid in an unchanged host `impl`. **Host-type removal therefore requires a
host source edit on Rust** (delete the stale `type … = …;`, plus a stale method
override whose signature depends on it). A host migrating across an independent
`host fn` removal does not edit its impl. The rule is uniform for role-bearing
nullary, roleless nullary, and parameterized host types.

The exact emitter site is the retained-site filter in `emit_deprecated_host_items` in
[`kio-rs/src/backends/rust/emit.rs`](../../kio-rs/src/backends/rust/emit.rs),
whose comment cites this subsection in turn.

### Incompatible retained declaration epochs are not source-stable on Rust

One generated Rust type identity cannot describe two incompatible exact
declaration epochs. Under the shared
[`README.md` rule](README.md#incompatible-retained-declaration-epochs), Rust
omits every retained trait method, carrier, and support declaration that
depends on the conflict. An affected old `impl` must delete or rewrite the
stale method item and any reference to an omitted generated type; otherwise it
has an orphan trait method or an unresolved type. Current implementations
still supply only live items.

The shared degradation site is
`PreparedBoundaryCallableSitesCollector::preflight_retained_nominal_conflicts`
in [`boundary_facade.rs`](../../kio-rs/src/backends/boundary_facade.rs); its
comment cites the shared rule's explicit backend fan-out to this subsection.

### Function arity follows the Kio type

Rust adds no backend-specific arity relation. `(A & B) -> C` and `A -> B -> C`
are different Kio/System-F types: the first consumes one product-domain layer,
while the second consumes two application layers. Changing between them is an
ordinary type modification under the
[`kio sig` compatibility relation](../versioning.md#the-compatibility-relation),
not a type-preserving arity reshape.

## Boundary semantics

This backend inherits the cross-cutting properties from
[`README.md`](README.md). The notes below cover only the
Rust-specific instantiations.

- **[§ 1 Synchronous calling.](README.md#1-synchronous-single-threaded-re-entrant-calling-convention)**
  A host calling `pkg.x()` blocks until `x` returns; package code
  invoking a host-trait method blocks until the host's
  implementation returns. The package runs on whichever thread
  invoked it and inherits the host's threading model. Re-entrancy
  is permitted: a host method invoked from a package call may call
  back into `Package<H>` methods.
- **[§ 2 Type erasure.](README.md#2-type-erasure-at-the-ffi)**
  Generic host methods use representation markers. A `[A]`-quantified
  `host fn` `host fn id[A](v: A) -> A;` in module `m` emits
  `fn id<A: KioType>(&self, v: A::Facade) -> A::Facade;`. A unique Kio
  type-parameter name stays readable. When distinct source binders with the
  same spelling enter one Rust generic scope, later binders receive a
  deterministic backend-reserved spelling keyed by their semantic binder
  identity; their source order and references are unchanged. See
  [§ Item naming](#item-naming).
  A rank-N value parameter uses a structurally shared public callable whose generic
  method retains the inner marker binder; only the package body's backing
  value is erased. Ordinary function values use the named
  `KioFn1<Domain, Result>` descriptor, with arity-specific views at ordinary declared callback leaves. See [Exports](#exports) for native
  generic export arguments and results.
- **[§ 3 FFI additivity.](README.md#3-ffi-additivity)**
  Adding `pub` items to a bridged module's source tree is strictly
  additive at the emitted crate: new methods appear on that module's generated
  namespace handle alongside existing ones without breaking host call sites.
  `host fn` additions are *not* covered — they extend the host trait, which is
  a contract-surface change.
- **[§ 5 Exception propagation.](README.md#5-exception-propagation)**
  A host method that panics propagates through the Kio call stack
  unchanged and emerges from the originating `pkg.x()` call site.
  The package wraps no host invocation in `catch_unwind`. The
  package's own runtime guards (most commonly `__absurd__` on an
  exhausted `!` value) panic through the host call stack the same
  way.
- **§§ 4, 6, 7** (package isolation, well-foundedness inheritance,
  behavioral additivity) apply unchanged.
- **Open-world compilation.** Each generated marker, nominal carrier,
  constructor witness, rank-N scheme, parameterized-host carrier, and optional
  presentation helper is keyed only by its exact prepared type/declaration/site
  identity. `KioType` implementations are local and sealed; trait-implementation
  discovery, module occupancy, and unrelated declarations do not select an
  existing facade equation. Adding a declaration therefore adds only newly
  reachable items and cannot change the marker or `Facade` of an existing
  boundary occurrence.

## FFI surface

Host values follow the shared
[declared-type responsibility](README.md#11-host-values-satisfy-their-declared-types).

### Atomic types (governed by `role`)

A `host type Foo role(r)` declaration remains an exact host-selected Rust
type. The role adds the standard construction capability for its literal
primitive:

| `role(...)` | Required associated-type bound |
| --- | --- |
| `role(i8)` … `role(i128)` | `From<i8>` … `From<i128>` |
| `role(u8)` … `role(u128)` | `From<u8>` … `From<u128>` |
| `role(f32)`, `role(f64)` | `From<f32>`, `From<f64>` |
| `role(bool)` | `From<bool>` |
| `role(str)` | `From<String>` |

These bounds apply to the declaration, whether or not a particular host fn
currently consumes a literal. They are the only role-specific conversion
surface: there are no generated converter methods, `AsRef` requirements, or
primitive passthrough special cases. A host may select the primitive itself or
a local nominal wrapper that implements the corresponding standard `From`
trait. All host associated types also carry the ordinary `Clone + PartialEq +
'static` bounds.

The typechecker admits a lexical literal only when its primitive kind matches
the `role` on the exact host-type declaration selected by annotation or
context. Selecting an exact type never bypasses that match: a mismatched role,
or a roleless host type, is rejected before emission. An admitted literal is
constructed as the selected associated type through that declaration's
`From` implementation; Rust exposes no all-shape literal ingress. A
numeric `From` input is the [value already selected by Kio](../language.md#literals),
and the host implementation must preserve it. A
conditional over a `role(bool)` type compares its exact value with the exact
value constructed from `true`; it does not compare the host value directly
with primitive `bool`.

`role(str)` uses the selected associated type by value in every public
occurrence. A direct parameter in module `app` is
`<Self as crate::host::app::Host>::String`; a structural slot contains that same value; a callable
leg and `ffi.rs` alias name it without an added lifetime. This uniform owned
facade is what lets `KioNative`, structural markers, and function markers
compose without occurrence-sensitive exceptions.

### Non-atomic host types

A nullary `host type Foo;` declaration without a `role(...)` annotation uses
the same exact associated-type representation as a role-bearing host type, but
adds no `From<primitive>` capability. A parameterized declaration instead has
one declaration-owned storage entry and a generated carrier type. Its
storage is deliberately independent of the type arguments: the exact Kio
application is carried by the local carrier, and only that generated carrier
can translate the storage token at the public boundary.

```kio
// module app
host type Array[T];
host fn array_push[T](a: Array[T], v: T);
```

emits

```rust
pub trait Host: Clone + 'static {
    type Array: Clone + PartialEq + 'static;

    fn array_push<A: KioType>(
        &self,
        a: crate::shapes::app::Array<Self, A>,
        v: A::Facade,
    ) where Self: crate::host::Host;
}

pub struct Array<H: crate::host::Host, A: KioType>(/* private */);

impl<H: crate::host::Host, A: KioType> Array<H, A> {
    pub fn from_storage(value: <H as crate::host::app::Host>::Array) -> Self;
    pub fn storage(&self) -> <H as crate::host::app::Host>::Array;
    pub fn into_storage(self) -> <H as crate::host::app::Host>::Array;
}
```

The generated carrier implements `KioType` with `Facade = Self`. The facade privately carries a
`KioStoredValue`; its three storage methods are the only host integration
surface. `storage()` recovers a clone of the selected storage.
`into_storage()` additionally consumes the carrier, but it also recovers a
clone because the opaque token may be shared. Both operations perform a
constant-time token downcast followed by the host-selected `DStorage::clone`
cost. The carrier's `Clone` clones the token and its `PartialEq` decodes and
compares the selected `DStorage`.
`crate::shapes::app::ArrayConstructor<H>` implements `KioTypeConstructor1`
with `Apply<A> = crate::shapes::app::Array<H, A>`. A direct application
and application through the witness therefore use the same carrier.

The host owns the invariant that every token it places under an applied
carrier was encoded for that exact declaration-and-application marker.
Attaching it to a marker whose storage contract it does not satisfy violates
the invariant. If the
selected decoder is representation-incompatible, decoding deterministically
panics. A representation-compatible decoder may instead succeed, but that
possibility is not a compatibility guarantee for any marker pair and does not
make the attachment valid. Generated conversions are safe Rust and contain no
unchecked cast, so neither outcome causes undefined behavior. The storage may
use reference identity for `PartialEq`; the trait does not require structural
equality of hidden native contents. This declaration-owned carrier is required
for every parameterized host type, including familiar `Box`- or
`Array`-shaped declarations. Rust's stable type system cannot state an
arbitrary host-selected type-constructor equality, so the public contract does
not claim one.

An external mutable array binding can use the public opaque-token protocol
without exposing or guessing `A::Facade` inside its invariant storage:

```rust
#[derive(Clone)]
struct ArrayStorage(Rc<RefCell<Vec<KioStoredValue>>>);

impl PartialEq for ArrayStorage {
    fn eq(&self, other: &Self) -> bool { Rc::ptr_eq(&self.0, &other.0) }
}

impl crate::host::app::Host for MyHost {
    type Array = ArrayStorage;

    fn array_push<A: KioType>(
        &self,
        a: crate::shapes::app::Array<Self, A>,
        value: A::Facade,
    ) {
        let storage = a.storage();
        storage.0.borrow_mut().push(KioValue::<A>::pack(value).into_stored());
    }
}
```

A matching read removes or clones the stored token, calls
`token.assume_type::<A>().unpack()`, and returns `A::Facade`. The slot must
contain a value for `A` under the Kio application’s generic substitution. An
incompatible representation deterministically panics; a compatible
representation may decode, without guaranteeing that outcome for any marker
pair.

### Structural and nominal types

Owned or cloned facade values follow the shared
[unchanged-data rule](README.md#10-shared-data-stays-unchanged); a token clone
does not grant permission to mutate shared Kio data.

Anonymous structural values built from `&` / `|` cross the FFI as the
Rust-native `Product` record and `Sum` enum. A nominal entry creates a
declaration-owned carrier with private erased storage; the host constructs or
inspects that value through its public constructor/projector capabilities. The
nominal carrier is not an anonymous structural record or enum.

Rust realizes the shared [facade-topology and execution-provenance
contract](README.md#facade-topology-and-execution-provenance) through a
compositional marker translation, preserving the shared
[generic substitution and opaque-constructor contract](README.md#generic-substitution-and-opaque-constructors).
Every saturated Kio type has a local sealed
marker implementing `KioType`; its associated `Facade` is the Rust value type
that crosses the boundary. The canonical structural equations are:

```rust
KioProduct<A, B>::Facade = Product<A::Facade, B::Facade>
KioSum<A, B>::Facade     = Sum<A::Facade, B::Facade>
```

Because Kio's `&` / `|` trees are binary and right-associated, these equations
apply recursively. `A & B & C` therefore has facade
`Product<A::Facade, Product<B::Facade, C::Facade>>`; it is not a distinct
three-payload signature wrapper. Substituting `T := KioProduct<B, C>` into
`KioProduct<A, T>` produces that same Rust type definitionally. Sums obey the
same equation. This substitution-stable equation is part of Rust's
compositional marker facade; it does not prescribe another backend's public
structural representation.

`Product<A, B>` is a public struct with fields `_0` and `_1`; `Sum<A, B>` is a
public enum with variants `Left` and `Right`. Both implement `Clone` only when every
payload does, and `PartialEq` only when every payload does. Rust uses these
canonical binary types directly. Stable per-boundary aliases in `ffi` may name
an occurrence, but no semantic-keyed structural wrapper competes with the
signature type. Adding another declaration therefore cannot change an
existing facade or alias.

`Product` supports conversion to and from a pair using Rust's `From`
and `Into`. The crate also supplies these conversions for each distinct
product width exposed as a value in a boundary signature or public alias,
including product arguments, callback domains and transparent payloads.
Separate parameters of a declared function do not themselves contribute
a product width. These implementations belong to the shared `Product`
type, including when a retained signature contributes the width.
The declaration width of a frozen alias and the width of its application
both count. For example, `Triple[T] = A & B & T` in a retained
`Triple[C & D]` supports splitting the value into three or four parts.

For width `n`, the tuple contains the first `n - 1` heads followed by the
remaining tail. The tuple pattern or expected type selects the width.
Left groups and nominal values stay intact. For example, the triple
`(A, B, C)` converts to and from `Product<A, Product<B, C>>`, while
a pair pattern on the same value yields `(A, Product<B, C>)`.
Owned conversions move the fields. Converting `&Product` yields a tuple
of shared references with the same lifetime. Neither operation clones
fields or changes the representation held by a generic container.

An exported row alias with public component types has a Rust type alias under
`shapes::<declaring module path>`. The alias names the canonical
product and can be used in place of that product in APIs and generic
applications. A source binder unused by the product has no Rust parameter.
Value signatures use the written row name where the Rust alias names that
occurrence. Distinct source names keep their own spellings even when they
denote equal products. Exact storage and higher-kinded indices use the
representation markers described below.

A written public sum such as `Lookup_result = Contact | Not_found` also
has a source-owned alias under `shapes::<declaring module path>`. It names
the canonical `Sum` and preserves written component aliases such as
`Contact`. Host and exported signatures use `LookupResult` where written.
An equivalent anonymous sum still uses `Sum` and the usual boundary
aliases. The sum supports the same `Left` and `Right` patterns and
generic applications. It contributes no product field view.

For a product, the corresponding `shapes::<declaring module path>` struct provides
named fields and explicit `From` conversions in both directions. Each view
belongs to its source declaration, so separate aliases with the same product
type can each supply a view. Field names follow the selected row keys in
snake case, with `_N` for positional slots. A view moves exact field carriers.
A field can also use its native primitive payload when the nominal constructor and
projector are both public and the host selects the exact primitive type for
the payload binding. This conversion uses those members and has their usual
cost. With a custom host binding or restricted nominal members, use the
exact carrier in the fields struct. Converting a view works on a single
product, leaving opaque constructor storage to the constructor's existing
interface.

The alias uses its Rust type spelling and the view appends `Fields`. Both
compete in the same module's Rust type namespace. A collision uses the
[shared allocation rules](README.md#public-name-allocation), with underscores
appended to find an available spelling. A source module at the reserved
`shapes::nominal` path uses the same allocation rule.

The marker/facade leaves map as follows:

- Canonical Unit and Bottom have generated local markers whose facades are
  `()` and `!` respectively.
- An exact nullary host atom has a generated marker whose facade is the host's
  module-qualified associated type. A parameterized host application uses its
  generated source-owned carrier as its own descriptor.
- Where the signature takes a representation marker, a quantified kind-`*`
  type uses `A: KioType` and the value occurrence is `A::Facade`.
  At a host-authored concrete call to such an interface,
  `KioNative<T>` supplies `Facade = T` for any `T: Clone + 'static` without
  requiring the host to implement the sealed trait.
- A function's descriptor and canonical value are `KioFn1<Domain, Result>`.
  An ordinary declared callback argument or result can expose an arity-specific view.
- A saturated constructor application uses `F::Apply<A, ...>` as its
  descriptor and that descriptor's `Facade` as its Rust value.
- A public newtype carrier `shapes::nominal::<declaring module path>::<Name><H, ...>`
  is its own descriptor and facade; its selected constructor and projector
  are its only payload capabilities.

Examples (where `T1` and `T2` are public newtypes):

| Kio type | Rust boundary type |
| --- | --- |
| `I32 & Str` | `Product<<H as crate::host::app::Host>::I32, <H as crate::host::app::Host>::Str>` |
| `I32 \| Str` | `Sum<<H as crate::host::app::Host>::I32, <H as crate::host::app::Host>::Str>` |
| `T1 & T2` | `Product<T1<H>, T2<H>>` |
| `T1 \| T2` | `Sum<T1<H>, T2<H>>` |
| `I32 & Str & Bool` | `Product<<H as crate::host::app::Host>::I32, Product<<H as crate::host::app::Host>::Str, <H as crate::host::app::Host>::Bool>>` |

#### Conversion semantics

The package keeps its erased body representation private. Hosts exchange
exact typed facades or the opaque, cloneable `KioStoredValue` carrier through
the documented marker operations (§ Higher-kinded types); the carrier does
not expose its raw storage. Product and sum conversions preserve the canonical
binary facade structure described above.

The per-signature wrapper at every exported-function / host-fn boundary
bridges the erased internal rep and the exact typed facade on the way
out and back on the way in:

- **Export entry.** Each parameter converts from its marker's `Facade` through
  `KioType::into_stored` before the body sees it. Structural marker conversions
  recurse over the exact binary product/sum spine.
- **Export return.** The body's stored result converts through
  the selected descriptor to the exact facade before crossing back to the host.
- **Host call.** Each value-arg whose declared slot type is a compound
  converts from erased to its exact typed facade before the host receives
  it; the host's returned compound converts from the typed facade
  back to stored form on the way into the body. Generic-position slots
  (`state: S` in `fn loop[S][R](p0: …, state: S) -> R`) cross as
  `S::Facade` for `S: KioType`; containers retain them as `KioValue<S>` and
  the body holds their opaque stored token.
- **Callable slots.** A function crossing the FFI uses the named
  `KioFnN<...>` facade. `KioFnN::new` accepts a Rust closure and `call` invokes
  it through the marker-directed conversions. Its declared parameter and
  return types live on the FFI surface independently. The callable's arity follows
  the cross-backend value-group rule: a `fn step(callback: ((I32 & Str & Bool)
  -> I32)) -> I32` receives a callback with one product-valued argument,
  callable with the canonical right-nested product facade (and its stable
  alias in `ffi.rs`). The product
  slot stores each associated type by value, including its `Str` field. The
  package-side wrapper rebuilds
  the erased nested-binary value when the Kio body binds the whole
  product, and it performs the symmetric conversion for compound return
  legs and for closures the host hands back to the package.
  Generic-position legs (a tparam-typed param or return) flow through the
  marker's `Facade` at the FFI and its stored token inside the body — the same
  rule as the host-call generic slot above.

**Recursive newtypes.** Every public newtype, including a directly or mutually
recursive one, crosses as its exact declaration-owned nominal carrier. The
carrier keeps erased recursive storage private and exposes the payload only
through the selected constructor/projector methods, whose signatures retain
the exact prepared payload facade. A recursive occurrence therefore remains
the same nominal Rust type in an enclosing product, sum, constructor, or
projector signature; `KioStoredValue` never becomes a nominal value's public
facade type.

Hosts must not introspect a value of structural type across Kio versions
assuming a particular *internal* shape — the body rep is erased and internal;
the canonical `KioType::Facade` equation is the public contract.

**Equality.** `Product` / `Sum` implement `PartialEq` exactly when all of their
concrete payload arguments do. A nominal carrier whose payload is
private erased storage exposes no `PartialEq` implementation merely by virtue
of that storage; no unconditional derive strengthens the declaration's
capabilities.

**Mutation and aliasing.** Facade conversion owns or clones values according to
the public method signature. `KioStoredValue::clone` clones its reference-counted
token. A declaration-owned parameterized-host `storage()` clones `DStorage`;
`into_storage()` consumes the carrier but also recovers a clone because the
token may be shared. The package does not obtain a mutable native reference
through the opaque token.

### Carve-outs

A function type has one domain and a result. Its canonical Rust value is
also its sealed descriptor:

```rust
pub struct KioFn1<A: KioType, R: KioType>(/* private stored token */);

impl<A: KioType, R: KioType> KioFn1<A, R> {
    pub fn new(f: impl Fn(A::Facade) -> R::Facade + 'static) -> Self;
    pub fn call(&self, a: A::Facade) -> R::Facade;
}
```

Named Rust methods keep their source parameters. Calling a named nullary
export uses `pkg.api.run()`. A callback that is the entire argument or
result of an ordinary declaration uses its native arity view. A direct Unit
callback takes `.call()` and accepts `KioFn0::new(|| ...)`. A substituted
single argument retains its slot when its type becomes Unit. In a product,
sum, type argument, or polymorphic result, a Unit-domain function uses
`KioFn1<KioUnit, R>` and `.call(())`. A product domain takes one `Product`
argument. The native view and the canonical function convert with `.into()`;
these conversions move the same callable without running it.
`KioFunctionN<..., R>` is a transparent type alias for the canonical
`KioFn1<Domain, R>`, where the domain groups the indicated arguments.

The unit value `()` flows as Rust `()` unchanged — no wrapping.

#### Representation witness API, safety, and coherence

The public core is generated schematically as follows (arity-specific forms
repeat the same contract):

```rust
pub struct KioStoredValue(/* private */);

impl KioStoredValue {
    pub fn assume_type<A: KioType>(self) -> KioValue<A>;
}

pub trait KioType: __kio_type_private::Sealed + Clone + 'static {
    type Facade: Clone + 'static;
    fn into_stored(value: Self::Facade) -> KioStoredValue;
}

pub struct KioNative<T: Clone + 'static>(/* marker */);
pub struct KioValue<A: KioType>(/* private stored token and marker */);

impl<A: KioType> KioValue<A> {
    pub fn pack(value: A::Facade) -> Self;
    pub fn unpack(self) -> A::Facade;
    pub fn into_stored(self) -> KioStoredValue;
    pub fn stored(&self) -> KioStoredValue;
}
```

`KioNative<T>` is the emitted crate's local marker with `Facade = T`; it lets a
host instantiate a Kio kind-`*` binder with an arbitrary `T: Clone + 'static`
without implementing a foreign trait for a foreign type. `KioType` itself is
sealed. Its public implementations are the generated/local unit, bottom,
native, codec-backed, structural, function, nominal, and rank-N marker
classes; the generated crate also has one private erased ingress marker whose
facade is `KioStoredValue`. That prevents
overlapping blanket implementations and avoids Rust's orphan/coherence traps.
It is compile-time machinery, not an object-safe interface, and emitted code
never forms `dyn KioType`. `KioTypeConstructorN` is likewise used only as a
generic bound and its associated type chooses the application descriptor.

`KioStoredValue` is nameable and `Clone`, but its raw erased-token constructor,
field, and downcast are crate-private. `KioValue<A>::pack` and `unpack` retain the element type
throughout an ordinary typed round trip. Heterogeneous host storage may erase
that association with `into_stored`; `KioStoredValue::assume_type::<A>()`
restores it under the host's storage invariant. It moves the token into a
typed wrapper without inspecting, allocating or decoding it. Only `unpack`
runs the selected decoder. The host must establish that the slot represents
the requested Kio element under generic substitution. A representation-incompatible decode
deterministically panics. A representation-compatible decode may succeed, but
that possibility guarantees nothing about any marker pair and does not make
the re-tag valid. Generated safe Rust cannot cause undefined behavior. Values
kept under the matching marker do not encounter a representation-mismatch
panic; ordinary host operations such as `Clone` retain their own behavior.
The associated `Apply` descriptor determines both the exact facade of a
constructor application and its substitution-stable representation. Storage
under a generic argument uses the descriptor recursively. For example, the
identity constructor selects `A` itself. A constructor presenting an
`Option<A::Facade>` may select `KioEncoded<OptionalCodec<A>>`. Its
`KioCodec` implementation declares `type Facade` and the two methods
`into_stored(value: Self::Facade) -> KioStoredValue` and
`from_stored(value: KioStoredValue) -> Self::Facade`. It packs each present
element through `A`, so the stored option has the same representation at
every instantiation.

#### Cost and source compatibility

Entering erased storage may allocate a reference-counted token; cloning a
stored value increments its reference count. Structural conversion follows
the binary spine. `KioValue<A>` lets a generated container retain the token
and recover its typed facade at the public boundary. A constructor-selected codec may translate element-wise between
the exact facade and substitution-stable opaque-token storage. This is typed
boundary conversion, not an HKT-specific body walk; the
`Option<KioStoredValue>` realization uses one explicit element-wise
`Option::map` in each direction. A token-backed nominal or application marker
can transfer the
existing token directly; a native marker may allocate on ingress and clone-
recover its value on egress, while a structural marker traverses its structure.
Host storage cloning costs whatever the selected `DStorage::clone` costs.

Generic host implementations use `A::Facade`, and parameterized host storage
uses its declaration-owned carrier. `KioTypeConstructorN` defines the
marker-valued `F::Apply<...>` relation and the descriptor supplies the Rust facade. A `role(str)` host method takes its exact selected
facade by value.

## Package API

The `pub struct Package<H: host::Host>` returned from `create`
exposes one field per bridged top-level module. Those fields lead to the
generated namespace handles described below.

### Exports

Each bridged module's `pub fn` becomes a method on that module's generated
namespace handle. Its parameter and result types follow the FFI mapping above.
When a kind-`*` binder occurs only as a whole export parameter or result,
the export has a descriptor parameter `A: KioType` and a Rust value parameter
`AValue: KioRepresentation<A>`. All source descriptor parameters appear first,
in source order. The corresponding value parameters follow in the same order.
For `id[A](v: A) -> A`, the argument and return both have type `AValue`.
Rust infers an ordinary native scalar, foreign type, or captured closure from
the call. A native result annotation also participates in inference. A grouped
product parameter keeps its source-declared grouping and can infer a direct
value type for each of its exposed component slots.

The sealed `KioRepresentation` relation uses the selected descriptor's storage
conversion. A native Rust `T` represents `KioNative<T>`; a generated product,
sum, nominal carrier, or polymorphic callable also represents its semantic
descriptor. When both interpretations apply, the caller selects one. For
`type Pair = KioProduct<KioNative<L>, KioNative<R>>`, `load_any::<Pair, _>()`
produces a native `Product<L, R>` from a Kio-created pair, including two
independently opened existential components. `id::<Pair, _>(pair)` selects the
same structural interpretation on ingress and egress. `KioNative<Product<L, R>>`
selects the entire Rust object as an opaque atom. Generic Rust forwarding code
that preserves a caller's descriptor carries the same `KioRepresentation<A>`
bound. For any descriptor `M`, including a host-defined codec, `KioValue<M>`
can receive or supply its existing stored value. A result such as
`load_any::<M, KioValue<_>>().unpack()` returns `M::Facade`.

A binder nested in another type uses its exact representation marker.
For example, in `pub fn preserve[A](value: A, boxed: Box[A]) -> Box[A]`,
the generated host-type carrier for `Box[A]` uses `A: KioType` and the
`value` parameter uses the same marker's `A::Facade`. When an explicit
marker argument denotes an ordinary Rust `T`, use `KioNative<T>`.
Higher-kinded binders use `KioTypeConstructorN`, and escaping polymorphic
values retain the stage-specific interface described under
[higher-rank value parameters](#higher-rank-value-parameters).

A bridged module's `pub` type is exported under its exact declaration path,
`shapes::nominal::<declaring module path>::<TypeName>`.
The type exists even when it has no public constructor or projector, so it
also serves as that newtype's per-type handle. Every newtype shares this rule;
there is no separate label-generated-vs-explicit namespace branch.

The exposed surface is **namespaced by the declaring module's path**:
the package surfaces a nested namespace field per path segment, so a
`pub fn answer` in module `pkg/main` is reached as `package.pkg.main.answer()`,
a `pub fn greet` in module `pkg/api` as `package.pkg.api.greet()`, and
`pkg/util/text` contributes methods under `package.pkg.util.text`. Because the
namespace is preserved, two `pub fn main`s in different bridged modules
(`a/main` and `b/main`) are distinct entries (`pkg.a.main.main()` and
`pkg.b.main.main()`); there is no leaf-name collision and no rename.

Each namespace field is a receiver parameterized by the same host type
`H`. Its public type lives in `exports`, with snake-case parent modules
and a PascalCase leaf. For example, `pkg.pkg.util.text` has type
`exports::pkg::util::Text<H>`, and `pkg.left.extra_leaf` has type
`exports::left::ExtraLeaf<H>`. The spelling preserves outer underscore
runs and applies the Rust keyword escapes. A receiver that holds only
child namespaces follows the same rule. The package, its namespace handles,
and callbacks bound to its host share the supplied host instance. Cloning one of these
handles shares that instance, and a retained callback can still use it after
the originating package handle is dropped.

### Newtype namespaces

Every public newtype has a declaration-specific
`shapes::nominal::<declaring module path>::<TypeName><__KioHost>` type,
whether it exports [zero, one, or two members](README.md#public-newtype-capabilities). Each `pub` constructor or
projector becomes an inherent
associated function; a non-`pub` member is absent. The resulting four
surfaces are:

| Public members | Rust boundary value |
| --- | --- |
| neither | nominal struct with hidden storage and no member methods |
| constructor only | nominal struct with hidden storage and only the constructor |
| projector only | nominal struct with hidden storage and only the projector |
| both | nominal struct with hidden storage and both selected methods |

For `pub type { Foo: T; }`, a host calls

```rust
let f = my_kiopkg::shapes::nominal::app::model::Foo::<MyHost>::mk(x);
let v = my_kiopkg::shapes::nominal::app::model::Foo::<MyHost>::get(f);
```

Each selected method retains the exact declared Kio member scheme after the
Rust boundary mapping, including universal generics and function-valued
payloads. Every kind-`*` binder is a `KioType` marker. A kind-`*→…→*` binder
uses `KioTypeConstructorN`. The Rust value for `F[A₁]…[Aₙ]` has type
`<F::Apply<A₁, …, Aₙ> as KioType>::Facade`.
An existential projector remains CPS-shaped;
each hidden binder is represented by a declaration-and-slot-owned sealed
`KioType` witness whose facade is opaque to the caller, so repeated uses retain
one exact identity without exposing `KioStoredValue`. Canonical Unit contributes no runtime
argument to the private payload operation. Its specialized continuation takes one `()` argument. No surface exposes a raw field or
tuple-struct constructor.

A parametric newtype threads each source kind-`*` parameter as a `KioType`
marker, not as an unconstrained Rust value type. Its declaration-owned carrier
implements `KioType` with `Facade = Self`, and its public constructor/projector
payload uses `A::Facade` recursively. This same nominal carrier is used at
direct, substituted, recursive, and retained exact occurrences. A constructor witness
selecting this nominal produces the same carrier. Member visibility controls
its construction and projection capabilities.

The carrier identity is the exact declaring module plus newtype name.
Two same-leaf declarations in different modules therefore remain different
Rust types. Nominal identities are declaration-keyed inside
`shapes::nominal`; anonymous products and sums use the fixed canonical binary
markers/facades. Per-boundary `ffi` aliases name those same types. Neither
naming process consults an occupancy or declaration-order claim schedule.

This namespacing mirrors the JS backend's `pkg.<TypeName>.<member>`
([`js.md` § Public newtype namespaces](js.md#public-newtype-namespaces)).
Hosts crossing backends see the same per-newtype namespace in every
language.

A host that finds the `::<MyHost>` turbofish noisy may introduce a
type alias at its call boundary:

```rust
type Foo = my_kiopkg::shapes::nominal::app::model::Foo<MyHost>;

let f = Foo::mk(x);
let v = Foo::get(f);
```

## Higher-rank value parameters

A fn whose value-parameter type carries a `[T]` quantifier inside a
function-typed slot — `fn if_c[A](b: [T](T & T) -> T, x: A, y: A) -> A {
b[A](x, y) }` — is a *rank-N value parameter*. Rust has no closure type with
a type-generic `Fn::call`. The generated cloneable `KioForallN<S>` carrier
is its own sealed type descriptor. `N` is the kind arity of the next selected
binder and `S` identifies its residual type. The implementation trait for a
slot uses its source name and the `Impl` suffix. For a parameter `value`,
this is `ValueImpl<Value>`, with type arguments on `Value` when it depends
on the host or enclosing type binders. Its
`specialize<A>(&self)` method selects exactly one binder. The result may
itself be another rank-N value. The host constructs the slot with
`<slot>::new(implementation)`.

Public declarations use the contextual slot alias for a polymorphic value,
including an anonymous product field or an existential continuation. A source
row alias names the whole row when the signature uses that alias.

The scheme takes its closed-over types and constructors as type parameters.
Renaming a bound type or using the same scheme at another parameter, return,
or source alias preserves its Rust identity. A source type alias and its
independently written expansion can therefore share the same application
inside an opaque host container. Within a rank-N specialization a saturated
`F[A]` uses `F::Apply<A>` as its descriptor and that descriptor's `Facade`
as its value. Selecting a generated nominal constructor produces the original
nominal application, including when constructors are nested. For a constructor
of arity `N` greater than one, `KioBindN<F, A>` supplies the first argument
and forwards its remaining arguments to `F::Apply`. A generated partial
nominal constructor names that same witness.

A captured marker `X` retains its identity everywhere in the scheme,
including inside a host-owned `Vault<X>`. An existential projector infers its
result descriptor from its continuation. When that result is a Unit-domain
function, `Packed::get(value, continuation).call(())` invokes it directly.
A source-named callback alias can also be used as its explicit result type.

A function returned by specialization takes its single semantic domain. A
product domain is one `Product` argument. A Unit domain is one `()` argument,
including when written directly or supplied through a type parameter. Its
carrier is `KioFn1<KioUnit, R>` and its caller uses `.call(())`. Ordinary
named declarations with a Unit domain retain their nullary host signature.
Construction and
cloning do not run `specialize`; each selection runs that stage afresh and
propagates its effects or panic at that selection. Egress returns that carrier. Helper namespaces follow the source owner:
`ffi::env::<source module>::<function>` for host functions and
`ffi::exp::<source module>::<function>` for exports. Newtype members use
`ffi::exp::<source module>::<Type>::<member>`. Modules and functions use
native snake_case; newtypes and helper types use PascalCase. Source names
and generated names share [public-name allocation](README.md#public-name-allocation)
in their actual Rust scopes.

A non-Unit parameter alias uses its source name when it has a name without a
leading underscore. Parameters with a leading underscore and anonymous
parameters use `Input`, `Input2`, and successive one-based source slots.
This convention applies to helper names on live and retained sites. An ordinary
return alias uses `Output`. A function helper adds `Input` and `Output`
aliases for its non-Unit domain and result, numbering multiple source domain
slots as above. Callable descendants under a product, sum, or exposed type
application add `FieldN`, `ArmN`, or `TypeArgN`, where `N` is one-based
in the prepared layout. Opaque nominal payloads are exposed by their own
members.

A universal carrier pairs its type alias with an `Impl` trait alias. Its
selected result uses `Stage2` or a successive stage number while binders
remain, `Fn` for a terminal function, or `Value` for another non-Unit
result. A stage number refers to the binder position, so renaming a Kio
type variable preserves the helper name. For example, the callbacks of
`relay(value: [X][A] X -> X)` use `Value`, `ValueImpl`,
`ValueStage2<X>`, `ValueStage2Impl` and `ValueFn<X>`. The last alias
expands to the canonical callable, with only the outer marker it references.
An existential projector exposes the same role sequence starting from
`Continuation`. A nested callback uses the name of its enclosing slot as
context for its own helpers.

When a checked occurrence uses an emitted source alias, the helper refers to
that alias. Each helper retains the referenced host parameter first, then referenced
marker parameters in declaration order. The generic
implementation trait is used as a static bound.

Sharing changes source compatibility for hosts that previously implemented
separate site traits for the same Rust type. Distinct implementation types
can supply different behavior for equal schemes. A host that named an
opaque container indexed by an earlier native descriptor uses the
constructor-selected `Apply` descriptor for that index.

**Erased storage.** Erasing `T` does not flatten its `Forall` into the value
parameter list. The body stores a staged callable: applying the type binder
advances to the callable's next stage without accepting a term-level type
value, and the later function layer accepts the erased value parameters.
Every binder of an escaped value remains one callable stage: a work-free stage
returns the next callable, while a stage with computation performs it first.
A direct statically known call may compact adjacent leading type applications,
but computation cannot move past a later type or value application.

**Construction and invocation.** A lambda literal targeting a rank-N slot
(for example, `fn t() -> [A] (A & A) -> A { .[A](x, _y) { x } }`) is lowered
from its canonical nested `Forall` / `Function` tree. A call such as
`b[A](x, y)` advances the type stage and then calls the value stage; `A`
itself produces no Rust argument. Direct calls and computed rank-N values
follow the same tree, so a returned polymorphic value retains any preceding
computation rather than being flattened into its consumer's value call.

The public callable trait preserves the exact binder relation and source
application order. Private erasure does not change the types a host supplies
or receives, or move computation between callable stages.

## Higher-kinded types

The Rust backend is **type-erased internally** (§ Language families): Kio's
higher-kinded application carries no additional *body* representation. The
public facade nevertheless represents the complete type relation explicitly.
Every saturated type has a `KioType` descriptor. The constructor supplies
one associated descriptor for each application, and its `Facade` is the value
type at every occurrence, including nested applications in invariant storage.

```rust
pub trait KioTypeConstructor1: Clone + 'static {
    type Apply<A: KioType>: KioType;
}
```

A generated declaration-owned witness chooses the same exact carrier as a
direct nominal application. An external witness may select a native marker
or `KioEncoded<C>`. Its codec implements the substitution-stable storage
contract for the native facade. For example, an option codec packs each
present value through the selected element descriptor. When only the
associated facade appears in the arguments, a Rust caller supplies the
constructor explicitly, as in `pkg.api.touch::<Optional>(Some(()))`.
Different constructors may select the same facade.

A host-nameable partial nominal whose remaining declaration parameters are all
kind `*` uses a declaration-owned constructor witness for precisely its
remaining arity. If a declaration of total arity `n` has an admissible prefix
of `p < n` supplied arguments, the public witness has the schematic name
`shapes::app::ArrayConstructor<H>` at the empty prefix or
`shapes::app::PairConstructorAfter1<H, A>` after supplying one argument and
implements `KioTypeConstructor{n-p}`. Its `Apply` relation appends the remaining
markers and yields the same exact saturated declaration carrier used by a direct
nominal application. Captured higher-kinded parameters retain their matching
constructor bounds; a partial form whose *remaining* parameter is itself
higher-kinded has no `KioTypeConstructorN` witness because that trait consumes
only kind-`*` marker arguments. The declaration identity, prefix length, and
captured marker sequence alone determine each admitted name and relation;
unrelated declarations cannot change it.

The dictionary that underwrites a `Functor` / `Monad` instance is an
**ordinary value Kio threads explicitly** — Kio has no typeclasses, so an
instance is a `fn`-parameter value, never a host typeclass instance (see
[`README.md` § Higher-kinded types](README.md#higher-kinded-types)). The body
builds and applies it as an erased value; the generated
constructor/application markers and rank-N callables are boundary declarations,
not runtime HKT machinery.

## Polymorphic newtype payloads

A newtype whose payload is itself a polymorphic function — the dictionary pattern that underwrites `Functor[*F]`, `Monad[*F]`, and related abstractions — stores the complete staged callable in the body's universal erased representation. See [`backends/README.md` § Polymorphic newtype payloads](README.md#polymorphic-newtype-payloads) for the cross-cutting scheme; this section describes the Rust concretization.

```kio
pub type { Monad[*F]: [A][B](F[A] & (A -> F[B])) -> F[B]; }
```

The payload uses `F::Apply<A>` and `F::Apply<B>` recursively. Its shared
callable trait binds `A: KioType` and `B: KioType`. Its final value function
uses the canonical `KioFn1` facade.
Its private value uses the erased body representation. The adjacent binder run
remains an ordered pair of hidden callable stages, each returning the next
callable when it has no work.
The following value function remains a separate callable stage. A direct known
call may compact its leading type applications, but this stored first-class
payload may not.

**Stored generic values.** A generated container that retains a value of
abstract type `A` stores `KioValue<A>`, not `A::Facade` behind a guessed native
container equality. A polymorphic map-like operation unpacks through `A`, calls
its `KioFn1<A, B>` with `A::Facade`, and packs the `B::Facade` result as
`KioValue<B>`. The same rule applies when `A` or `B` is structural, nominal,
functional, existentially witnessed, or an abstract constructor application;
the marker algebra selects the conversion and the container keeps only the
opaque token.

**Constructor / projector.** The dictionary newtype keeps its erased staged
payload in private carrier storage. `mk` and `get` adapt the exact
public callable trait at that boundary without flattening its stages:

```rust
// public exact callable ↔ private staged callable ↔ nominal carrier
```

A `bind` call first performs the projected payload's type applications and
then invokes its stored value function. The projector neither forces nor
flattens those stages. Each application uses the codec selected by its
constructor. A token-backed nominal transfers its existing storage token.
Native and structural codecs retain their own allocation and conversion costs.

A dictionary that quantifies over `[**F]` uses `F::Apply<A, C>` for
`F[A][C]`; its Rust value is that marker's `Facade`. The emitter declares the
witness arities required by the package boundary.

## Item naming

Source-derived public Rust identifiers use
[host naming rules](README.md#source-derived-public-names): value and module
components retain snake case (`do_work` → `do_work`), while type components
use word casing (`Native_token` → `NativeToken`). Rust-reserved words require escaping, and
several lexical type binders sharing one Rust generic scope require
alpha-renaming. A keyword uses Rust's `r#` raw identifier syntax when
legal, as in `pkg.r#match()` and `pkg.r#extern()`. Rust disallows raw
identifiers for `self`, `Self`, `crate` and `super`. Append one underscore
to each of these words and to each spelling formed by adding only trailing
underscores to it. Thus `self` becomes `self_` and `self_` becomes `self__`
even when only one of the two is present. Independently generated paths
stay distinct as modules and declarations are added. For a repeated type
binder spelling, the first binder keeps the readable source spelling and each
later binder uses a deterministic `__KioType_<binder identity>` spelling. Kio
type identifiers cannot begin `__`, so that class is outside the image of
source names; declaration and use sites share the same semantic-binder map.

Newtype-member access is namespaced under the emitted newtype struct.
For a `Foo` declared in `app/model`, `Foo.mk` becomes
`shapes::nominal::app::model::Foo::<MyHost>::mk`, not a flattened
`pkg.foo_mk`.
See § Newtype namespaces above. The
namespacing brings Rust in line with the JS backend's
`pkg.<TypeName>.<member>` shape.

Every nominal declaration uses the same nested path regardless of member
visibility or package occupancy:
`shapes::nominal::<escaped module segment>…::<escaped TypeName>`.
Each Kio module segment retains its snake spelling before Rust-keyword
escaping. The type leaf uses word casing before keyword escaping.
There are no flat aliases, module-path concatenations, collision hashes, or
visibility-dependent carrier spellings.

Source-readable nominal constructor, type-marker, host-carrier, callable-site,
and `forall` owner frames word-case each source component before escaping
remaining `_` as `_u` and `/` as `_s`. Callable helper namespaces and role
names follow the source occurrence described under [Higher-rank value parameters](#higher-rank-value-parameters).

Fixed algebra names include `KioUnit`, `KioBottom`, `Product`, `Sum`,
`KioType`, `KioRepresentation`, `KioNative`, `KioValue`, `KioStoredValue`, `KioProduct`, `KioSum`,
and the arity-indexed `KioFunctionN`, `KioFnN`, and `KioTypeConstructorN`.
Parameterized host carriers and exact nullary host descriptors use the
source-owned namespace, for example `shapes::app::Array<H, A>` and
`shapes::app::Count<H>`. A direct nullary occurrence continues to use the
host's native associated type. Constructor witnesses for host types and
public newtypes use a `Constructor` suffix in the same source-owned
namespace. A partial application with captured arguments adds `AfterN`,
where `N` counts the captured declaration parameters. These names share
the native scope and history-aware allocation of source row aliases.

## Worked example

```kio
// hello.pkg.kio
pkg hello;

build { target rust { out "out/rust/"; } }

bridge {
  hello;
  hello/**;
}
```

```kio
// hello.kio
mod hello;

host type I32 role(i32);
host type String role(str);

host fn print(p0: String);
host fn int_to_string(p0: I32) -> String;
```

```kio
// hello/main.kio
mod hello/main;

import hello {type I32; type String; fn print; fn int_to_string}

pub type { Hed: I32; Mid: String; }

pub fn main() {
  let r = (Hed.mk(42[I32]), Mid.mk("hi"[String]));
  let .(hed, mid) = r;
  print(int_to_string(Hed.get(hed)));
  print(", "[String]);
  print(Mid.get(mid))
}
```

Run `kio build rust`. The generated crate under `out/rust/` is named `hello`.
Create a host crate in the package root with this `Cargo.toml`:

```toml
[package]
name = "hello-host"
version = "0.1.0"
edition = "2024"

[dependencies]
hello = { path = "./out/rust" }
```

The generated `hello::host::hello::Host` trait requires an exact associated
type for each nullary host type. Roles add their standard `From` bounds.
The host selects the representation. Here the host chooses `i32` and `String`. Save this as
`src/main.rs`:

```rust
use hello::host::hello::Host;

#[derive(Clone)]
struct MyHost;

impl Host for MyHost {
    type I32 = i32;
    type String = String;

    fn print(&self, value: String) {
        print!("{value}");
    }

    fn int_to_string(&self, value: i32) -> String {
        value.to_string()
    }
}

fn main() {
    let pkg = hello::create(MyHost);
    pkg.hello.main.main();
}
```

Run `cargo run` from the host crate to print `42, hi`.

`Hed` and `Mid` are label-generated newtypes in module `hello/main`; their
nominal Rust types preserve that declaring path. To construct a `Hed` inside
the host's `main` (for example, to pass to an export that takes one), use its
public constructor:

```rust
let h = hello::shapes::nominal::hello::main::Hed::<MyHost>::mk(42_i32.into());
```

Or with a type alias for brevity:

```rust
type Hed = hello::shapes::nominal::hello::main::Hed<MyHost>;
let h = Hed::mk(42_i32.into());
```
