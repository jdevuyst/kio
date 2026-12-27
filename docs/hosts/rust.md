# Hosting Kio in Rust

**Host API stability:** `evolving`

Status policy: [Host API stability](../../specs/backends/README.md#host-api-stability).

You'll compile a Kio package to Rust, supply the operations it needs
from the host, and call its exports. See the
[Rust backend specification](../../specs/backends/rust.md) for the complete interface.

> **Known host-source compatibility caveat.** Removing a bridged `host type`
> requires an existing host to delete the stale associated-type entry from its
> host-trait `impl`. See the Rust contract's
> [host-type removal section](../../specs/backends/rust.md#host-type-removal-is-not-source-stable-on-rust).
> When retained signatures require incompatible epochs of one exact nominal
> declaration, Rust also omits the affected trait methods and types; existing
> host source must delete or rewrite those trait items and generated type
> references. See the contract's
> [incompatible-retained-epochs section](../../specs/backends/rust.md#incompatible-retained-declaration-epochs-are-not-source-stable-on-rust).

The generated crate uses the **Rust 2024 edition** and requires **Rust 1.100
or newer**. Its `Cargo.toml` declares the edition and minimum Rust version;
the host selects its own edition independently.
Kio's bottom type is the native Rust never type `!`, including in generic
arguments and associated types.

## The build target

The concrete generation baseline is `v1_100`. Write `baseline v1_100`
to keep that compatibility contract across compiler upgrades, or `baseline latest`
to follow the compiler's newest baseline. If you omit the field, `kio fmt`
pins the newest baseline by writing its concrete name. See
[baseline selection](../../specs/package.md#per-target-keys) for the shared rules.

A package emits to Rust by declaring a `rust` target in `<pkg>.pkg.kio`:

```kio {variant=package}
pkg greeter;

build {
  cache "out/.kio-cache/";

  target rust {
    out "out/rust/";
    baseline v1_100;
  };
}

bridge {
  greeter;
  greeter/**;
}
```

Cargo uses the Kio package name for the default dependency and crate
names. Set `naming { package "acme-greeter" }` to change the dependency
name in `Cargo.toml` while keeping the Rust call `greeter::create(host)`.
Set `naming { crate "billing" }` to call `billing::create(host)` while
keeping the Cargo dependency name. The two fields may appear together.
A Rust keyword takes a trailing underscore in the crate name, so
`pkg match` gives `match_::create(host)` and keeps the dependency name `match`.
For `pkg std`, write `std_::create(host)` and leave the Cargo dependency
name as `std`.

Keep the default `thread_safety local` when the package stays on one
thread. Your host can then use local mutable state such as `Rc<Cell<T>>`.
To pass a handle or callback to another thread, set `thread_safety send_sync`.
Rust will check that your host and the values it supplies implement both
`Send` and `Sync`. In either mode, calls run on the caller’s thread and
callbacks keep their original host alive. See the
[thread-safety contract](../../specs/backends/rust.md#thread-safety).

`kio build` or `kio build rust` writes a self-contained Cargo crate under `out/rust/`:

```text
out/rust/
├── Cargo.toml
└── src/
    ├── lib.rs
    ├── host.rs
    ├── shapes.rs
    ├── ffi.rs
    └── __kio_runtime.rs
```

`src/lib.rs` is the package surface, `src/host.rs` carries the host trait the
host implements, and `src/shapes.rs` holds Rust items for values that cross
the FFI. It includes the `KioType` representation markers, canonical binary
`Product` / `Sum` values, typed `KioFnN` callables, constructor witnesses, and nominal types mirrored under `shapes::nominal`. The erased value
token is opaque; host code works through these typed values.

### Building the sources yourself

Add `output source` to the `rust` target to omit `Cargo.toml`. Give the
generated library its own crate. In a host-owned manifest outside the
generated directory, set `[lib]`'s `path` to the generated `src/lib.rs`
and `name` to the desired crate name. Use edition 2024. This keeps the
runtime's crate-private operations behind the library boundary.

## Loading the package

A Rust host brings the package online in three steps.

### 1. Add the crate as a dependency

```toml
[dependencies]
greeter = { path = "./out/rust" }
```

### 2. Implement the host trait

Open `create` in Rustdoc to see which module traits the package needs.
Implement them all on one type. Rust then supplies `greeter::host::Host`
automatically. A module that only declares a host type still needs your
associated type choice. If the package needs no host types or functions,
call `create(())`.

For example, `print` in module `greeter` belongs to `host::greeter::Host`.

```kio {variant=module}
// src/greeter.kio
mod greeter;

host type String role(str);

host fn print(p0: String);
```

```rust
use greeter::host::greeter::Host;

#[derive(Clone)]
struct MyHost;

impl Host for MyHost {
    type String = String;

    fn print(&self, s: Self::String) {
        print!("{s}");
    }
}
```

Every nullary `host type` is an associated type on the generated Rust trait,
and its owner trait preserves the Kio declaration's identity. A role adds a
standard construction bound rather than choosing the representation: here
`role(str)` requires the selected associated type to implement `From<String>`, so the host may select
`String` or a local wrapper that implements that trait. Every string
occurrence uses that selected type by value: direct parameters, returns,
stored values, structures, and callbacks all share one facade. The host can
borrow it inside its implementation when useful. A literal is accepted only when its lexical kind matches the selected
declaration's role, then is constructed through that exact type's `From`
implementation. A mismatched role or a roleless host type cannot be a literal
annotation or contextual literal type.

Keep literal conversions and Boolean tests pure and infallible. For a
Boolean type `Flag`, comparison with `Flag::from(true)` must give its truth.
Kio can resolve a literal condition without running either operation.

For a parameterized host type such as `host type Array[A];`, choose one Rust
storage type for `Array`. The generated wrapper keeps track of the element
type separately. This supports Kio code that works with a type constructor
such as `Array` without knowing which element type it will contain.

The host trait requires `type Array: Clone + PartialEq + 'static;`. Its
generated `greeter::shapes::greeter::Array<Self, A>` carrier provides these operations:

```text
pub fn from_storage(value: <H as greeter::host::greeter::Host>::Array) -> Self;
pub fn storage(&self) -> <H as greeter::host::greeter::Host>::Array;
pub fn into_storage(self) -> <H as greeter::host::greeter::Host>::Array;
```

`storage()` recovers a clone of the host's selected storage. `into_storage()`
also recovers a clone, after consuming the carrier, because the opaque token
may be shared. Both operations perform a constant-time token downcast followed
by the host-selected storage's clone cost. The host keeps the invariant that
its storage contains the value for the carrier's declared application.

Use `greeter::shapes::greeter::ArrayConstructor<MyHost>` when a generic call
takes `Array` itself as a type argument. Applying that witness to an element
descriptor yields the same `Array<MyHost, A>` type as naming the carrier
directly.

Use `KioValue<A>` to keep a value together with its Kio element type. For
example, `KioNative<i32>` selects an ordinary Rust `i32`:

```rust
use greeter::shapes::{KioNative, KioValue};

fn main() {
    let held = KioValue::<KioNative<i32>>::pack(42);
    assert_eq!(held.unpack(), 42);
}
```

A host container that keeps different Kio element types in one Rust storage
type can store the token from `held.into_stored()`. On retrieval,
`token.assume_type::<A>()` attaches the element type established by the
container's contract. This operation moves the token without checking,
allocating or decoding it. Call `.unpack()` to recover `A::Facade`.
For example, an array operation reading a slot previously written for element
type `A` returns `token.assume_type::<A>().unpack()`.

The element type follows the Kio application under generic substitution.
A wrong selection can panic on decoding or accept a representation that
coincides. The same storage-wrapper approach applies to every
parameterized host declaration, including `Box[A]` and `Array[A]`. A host type
without parameters uses its selected native Rust type directly.

### 3. Instantiate and invoke

```rust
let pkg = greeter::create(MyHost);
pkg.greeter.main.main();
```

`create` returns a `greeter::Package<MyHost>`. Call the export `main` from
module `greeter/main` as `pkg.greeter.main.main()`. To name
`pkg.greeter.main` in a Rust signature, use
`greeter::exports::greeter::Main<MyHost>`. The factory takes ownership of
the supplied host. Package and namespace handles share that instance, and
a retained callback can still use it after the original handle is dropped.

Source-derived module and value components keep snake case (`my_module`,
`mk_pair`), and type components use word casing (`Native_token` →
`NativeToken`). Both preserve outer underscore runs.
Call a function named `match` as `r#match()`. Rust disallows that syntax for
`self`, `Self`, `crate` and `super`. For these words, add an underscore
even if the name already has trailing underscores. For example, call
`self` as `self_()` and `self_` as `self__()`.
Source-readable carrier and slot frames use the same conversion while keeping
their fixed role and index suffixes; semantic nominal identity is unchanged.

## Looking up a contact

This package accepts a contact ID and returns either a contact or
`Not_found`.

In a separate directory, save the module below as `src/contacts.kio`.
For `contacts.pkg.kio`, copy the [build target example](#the-build-target),
change `pkg greeter;` to `pkg contacts;` and replace the bridge with
`bridge { contacts }`.
Run `kio build rust`. In the host’s `Cargo.toml`, add
`contacts = { path = "./out/rust" }` under `[dependencies]`.

<!-- contacts-source -->
```kio {variant=module}
mod contacts;

host type Text role(str);

pub type { Contact_id: Text; Name: Text; Email: Text; Not_found: . }

pub type Contact = Name & Email;

host fn lookup(id: Contact_id) -> Contact | Not_found;

pub fn find_contact(id: Contact_id) -> Contact | Not_found { lookup(id) }
```

The host selects `String` for `Text`. `Contact` names the product that
crosses the boundary. The host constructs and reads its fields through
`ContactFields`, converting explicitly at the boundary of that view. A host
that selects its own `Text` type uses the `Name` and `Email` carriers in
those fields.

<!-- contacts-host -->
```rust
use contacts::host::contacts::Host;
use contacts::shapes::contacts::ContactFields;
use contacts::shapes::nominal::contacts::{ContactId, NotFound};
use contacts::shapes::contacts::Contact;
use contacts::shapes::Sum;

#[derive(Clone)]
struct Store;

impl Host for Store {
    type Text = String;

    fn lookup(&self, id: ContactId<Self>) -> Sum<Contact<Self>, NotFound<Self>> {
        if ContactId::get(id) == "1" {
            let fields = ContactFields {
                name: "Ada".to_owned(),
                email: "ada@example.test".to_owned(),
            };
            Sum::Left(fields.into())
        } else {
            Sum::Right(NotFound::mk(()))
        }
    }
}

fn main() {
    let api = contacts::create(Store).contacts;
    for key in ["1", "0"] {
        match api.find_contact(ContactId::mk(key.to_owned())) {
            Sum::Left(contact) => {
                let ContactFields { name, email }: ContactFields<String, String> = contact.into();
                println!("{name} <{email}>");
            }
            Sum::Right(_) => println!("Contact not found"),
        }
    }
}
```

```text
Ada <ada@example.test>
Contact not found
```

## Products, generic values and functions

For the examples in this section, add `src/greeter/api.kio` to the package:

```kio {file}
mod greeter/api;

import greeter { type String }

pub fn greeting(name: String) -> String & String & String { ("Hello, ", name, "!") }

pub fn id[A](value: A) -> A { value }

pub fn keep[*F][A](value: F[A] -> F[A]) -> (F[A] -> F[A]) { value }
```

Rebuild with `kio build rust` after adding the file.

### Unpack a product

Use a tuple pattern to name the parts of a greeting. Borrow from
`&parts` to read just the name. Move the fields out of `parts` when
you want to keep them. Neither conversion clones a string.

```rust
let parts = pkg.greeter.api.greeting("Ada".to_owned());
let (_, name, _) = (&parts).into();
assert_eq!(name, "Ada");

let (prefix, name, suffix) = parts.into();
assert_eq!(format!("{prefix}{name}{suffix}"), "Hello, Ada!");
```

To pass a product back to a function, use `(prefix, name, suffix).into()`
where Rust expects the product. To build it separately, use
`greeter::shapes::Product::from((prefix, name, suffix))`.

Every product supports a pair pattern. For a longer product,
`let (first, rest) = parts.into();` leaves the entire tail in `rest`.
You can also unpack the full width of any product in the package's
public interface. A group on the left stays together, so for
`(A & B) & C` use `let (left, c) = value.into();` and then
`let (a, b) = left.into();`.

### Choose the generic representation

`id` returns its argument. `keep` returns a callback unchanged, keeping its
container type `F` and element type `A`.

Keep shared tuple fields and nested Kio data unchanged while a retained
value or closure can still use them, even after a call returns. Construct a
changed tuple instead. A host-managed mutable `Box` may change through its
declared `get` and `set` host functions while the tuple keeps the same box.
See [shared data stays unchanged](../../specs/backends/README.md#10-shared-data-stays-unchanged).

Keep native values and erased storage consistent with the selected Kio type
marker. Rust's static types and representation conversions remain required;
they do not add a general runtime validation pass. See
[host values satisfy their declared types](../../specs/backends/README.md#11-host-values-satisfy-their-declared-types).

An ordinary generic export such as `id` accepts native Rust values directly,
including closures. Rust infers the type argument:

```rust
let result: String = pkg.greeter.api.id("hi".to_owned());
let add_one = pkg.greeter.api.id(|x: i32| x + 1);
assert_eq!(add_one(41), 42);
```

Rust infers a whole generic parameter or result from its native type. For an
export `load_any[A]() -> A`, an annotation such as `let n: i32 = pkg.api.load_any();`
selects the ordinary integer representation. When a generated product can also
be an opaque Rust value, select the Kio product explicitly. With
`type Pair = KioProduct<KioNative<Left>, KioNative<Right>>`,
`pkg.api.id::<Pair, _>(pair)` accepts a native `Product<Left, Right>`.
`let pair: Product<Left, Right> = pkg.api.load_any::<Pair, _>();` recovers a
pair constructed inside Kio. A named row parameter still accepts `pass_one(row)`.
For an arbitrary host-selected descriptor `M`, the existing typed token gives
the spelling `pkg.api.load_any::<M, KioValue<_>>().unpack()`.

If a signature includes both `value: A` and a
carrier such as `Box[A]`, the carrier and `value` share the same exact
representation marker. In that signature `A: KioType` describes the exact
representation, and `A::Facade` is the Rust type of `value`.
Generic host traits and higher-kinded interfaces also use markers.

`KioType` is sealed. Use one of the supplied markers when a signature
requires one. `KioNative<T>` selects an ordinary Rust value type `T`, and
`KioValue<A>` packs and unpacks values when host storage needs to retain them.

A unique source type-parameter name stays readable in generated Rust. If
lexically distinct Kio binders reuse a spelling and are combined into one Rust
generic scope, later binders receive deterministic reserved names while their
positions and references stay unchanged. Host code should use the exact
generic spelling shown by the generated signature or its stable `ffi` alias.

For a signature that uses the generated callable type `KioFn1<A, B>`, wrap
and invoke a unary function as follows:

```rust
use greeter::shapes::{KioFn1, KioNative};

let add_one = KioFn1::<KioNative<i32>, KioNative<i32>>::new(|x| x + 1);
assert_eq!(add_one.call(41), 42);
```

A named Rust method keeps its ordinary arguments, such as `pkg.api.run()`
or `pkg.api.split(left, right)`. When a callback is a whole declared argument
or result, its native view keeps the signature's arity. For example,
`pkg.api.offer().call()` calls a directly returned nullary callback.
In a generic value or a row, a function accepts its whole Kio domain:
`.call(())` for Unit or `.call(pair)` for a product. Use `.into()` when
moving between the ordinary view and the canonical callback. Both refer to
the same callable.

A rank-N value such as `[A] A -> A` has an implementation trait with a
generic `specialize<A: KioType>(&self)` method. For a closed parameter
named `relay::Value`, implement `relay::ValueImpl<relay::Value>` for your own
type, then pass `relay::Value::new(implementation)`. When the slot depends on
your host or an outer type, supply those arguments on the slot value alias.
The returned carrier has the same type wherever the scheme occurs and can
be used in a row or a host-owned container. Constructing or cloning it
preserves the callable. Each call to `specialize` executes exactly one
selection. A further universal binder or function remains a separate step.
For a callback returned by specialization, pass the whole domain in one
argument. Use `.specialize::<T>().call(())` for a Unit domain, including
when a type parameter was specialized to Unit. A named package function
with no arguments still takes none.

An existential getter infers its return type from a typed continuation.
If the result is itself a Unit-domain callback, call it directly with
`Packed::get(value, continuation).call(())`. An ordinary argument that expects
a nullary callback can receive that result with `.into()`.

For `pub fn relay(value: [X][A] X -> X)` in `contacts`, import the helper
module with `use contacts::ffi::exp::contacts::relay;`. Use `relay::Value`
for the first stage, `relay::ValueStage2<X>` for the second and
`relay::ValueFn<X>` for the resulting function. Implement `ValueImpl`
and `ValueStage2Impl` on your two host implementation types. The inner
stage declares `fn specialize<A: KioType>(&self) -> relay::ValueFn<X>`
and can return `relay::ValueFn::<X>::new(|value| value)` for identity. Construct that
stage with `relay::ValueStage2::<X>::new(implementation)`.

Generated method signatures use these names for polymorphic callbacks. For
example, a signature names the second field of an anonymous `row` parameter
`RowField2`. A signature written with a source row alias keeps that row name.

A written sum alias also names its canonical `Sum`. Declare
`Lookup_result = Contact | Not_found` and use it as the result type of
`lookup`. The Rust host method can then return
`shapes::contacts::LookupResult<Self>`.
Use the same `Sum::Left` and `Sum::Right` constructors and patterns with
either spelling.

Import host-function helpers from `ffi::env` under the same source module
paths. Ordinary return types use `Output`. A parameter called `pair` gives
`Pair`. A parameter called `_pair` or a bare destructuring pattern uses its
position, such as `Input` or `Input2`. Append `Input` or `Output` to name a callback's
domain or result, for example `ValueFnInput`. Polymorphic helper names
take `Impl` for the implementation trait, `Stage2` and successive stage
numbers for remaining universal binders, `Fn` for the resulting function,
or `Value` for another result. A Unit result needs no alias.

Newtype member helpers live under their source type and member modules.
An existential projector exposes `Continuation` and `ContinuationImpl`
under its member, with `ContinuationFnInput` for the payload of a
single-hidden-type projector. For callable descendants of anonymous
products, sums or exposed type arguments, the helpers add `Field1`,
`Arm1` or `TypeArg1` using the one-based slot number. Opaque payloads keep
their own public boundaries. All helper aliases take only the host and
marker arguments their types refer to, with the host first.
Rust closures cannot
have a type-generic call method, and the generated API does not try to make
this trait into a `dyn` object.

The constructor-witness trait is intentionally not sealed, so a host can
compose the generated marker algebra. Identity needs only its marker equation;
its selected descriptor supplies the storage codec:

```rust
use greeter::shapes::{KioCodec, KioEncoded, KioNative, KioStoredValue,
    KioType, KioTypeConstructor1};
use std::marker::PhantomData;

#[derive(Clone)]
struct Identity;

impl KioTypeConstructor1 for Identity {
    type Apply<A: KioType> = A;
}

#[derive(Clone)]
struct Optional;
struct OptionalCodec<A>(PhantomData<fn(A) -> A>);

impl<A: KioType> KioCodec for OptionalCodec<A> {
    type Facade = Option<A::Facade>;

    fn into_stored(value: Self::Facade) -> KioStoredValue {
        KioNative::<Option<KioStoredValue>>::into_stored(value.map(A::into_stored))
    }

    fn from_stored(value: KioStoredValue) -> Self::Facade {
        value.assume_type::<KioNative<Option<KioStoredValue>>>()
            .unpack()
            .map(|token| token.assume_type::<A>().unpack())
    }
}

impl KioTypeConstructor1 for Optional {
    type Apply<A: KioType> = KioEncoded<OptionalCodec<A>>;
}
```

Here the caller supplies and receives ordinary Rust options. The constructor's
`Apply` descriptor also packs and unpacks the elements when the application
occurs inside another container. If a generic function receives a value
of type `F[.]`, you can pass a native value directly with
`pkg.api.touch::<Optional>(Some(()))`. Specify the constructor where Rust
cannot infer it from the associated value type.

In these explicit higher-kinded interfaces, select `KioNative<T>` for a
native type and write a generic value's type as `A::Facade`. Wrap a
parameterized host declaration's selected storage in its generated carrier;
use `KioFnN` where the generated signature calls for that callable type.
Entering opaque storage may allocate a
reference-counted token; cloning that token increments its reference count.
A constructor-selected codec may translate element-wise between the exact
facade and stable opaque-token storage; the `Optional` example uses one
explicit element-wise `Option::map` in each direction. A token-backed marker
transfers the token directly; native and structural markers perform their
ordinary representation conversions.

## Newtypes

Every public newtype in a bridged module has a generated type at
`shapes::nominal::<declaring module path>::<TypeName>`, even when it has no
public constructor or projector. For example, a nominal `Token` declared in
`greeter/model` is `greeter::shapes::nominal::greeter::model::Token<MyHost>`.
Its public surface follows the members the package exposes:

- With no public members, it is an opaque Rust type.
- With only a public constructor, the host can create values but cannot
  inspect them.
- With only a public projector, the host can inspect values received from the
  package but cannot create them.
- With both public, the carrier exposes both selected methods while its
  storage remains private. Recursive and mutually recursive values keep this
  same exact nominal carrier; they never fall back to a public erased type.

Every form keeps storage private. Its methods retain universal generic and
function types after Rust's normal boundary mapping. A parameterized newtype
threads `A: KioType` through its nominal carrier and uses `A::Facade` in the
constructor/projector payload, so direct and substituted occurrences retain
one declaration-owned Rust type. A higher-kinded binder
uses a generated `KioTypeConstructorN` witness. Its `Apply` descriptor
selects the exact value type throughout the signature. An existential projector
selects its continuation at the hidden witness type and returns the
continuation's result. A specialized continuation with a Unit domain takes
one `()` argument.

Partially applying a known multi-parameter host type or newtype produces a
declaration-owned constructor witness when every remaining parameter has kind
`*`. Its generated name includes `_P<p>`, where `p` is the number of captured
prefix arguments, and its generic arguments carry those exact markers (with
constructor bounds retained for captured higher-kinded parameters). Applying
the remaining kind-`*` arguments reaches the same saturated declaration carrier
as a direct application; hosts do not invent a native constructor equality for
the partial form.

Each generated type belongs to one exact module-and-newtype declaration, so
same-named newtypes in different modules remain distinct. When another
boundary type contains an opaque or one-member newtype, it contains that type
as one value rather than exposing its hidden payload. The nested path is used
uniformly for zero-, one-, and two-member surfaces and depends only on that
declaration. Adding another newtype cannot rename an existing host type.

The tuple conversion in [Unpack a product](#unpack-a-product) leaves the
signature type unchanged. `A & B & C` uses
`Product<A::Facade, Product<B::Facade, C::Facade>>`, the same Rust type
as `A & T` when `T` is `B & C`. You can pass the result straight through a
generic function or keep it in a container and unpack it later.

## Removed host declarations

A removed host function whose frozen signature remains nameable is preserved
as a `#[deprecated]` trait method with a trapping default. New hosts may omit
it, and generated package code has no route to call it. Public aliases,
nominal carriers, representation and constructor witnesses, rank-N witnesses,
and site/declaration-owned support reached only from that history are
deprecated too; a live use keeps a shared declaration live and nondeprecated.
The canonical `Product` / `Sum` algebra itself is shared support and does not
become history-only.

Rust cannot retain an optional associated entry on stable Rust. After a
nullary `host type` is removed, an existing host must delete its stale facade
associated-type definition; after a parameterized one is removed, it deletes
the stale `Storage` definition. If a removed function's signature mentions that removed type, its
deprecated method is omitted as well, and an existing host must delete the
stale method override. This avoids imposing any history-only associated type
or method on a new host. See the matching limitation and compiler evidence in
[`specs/backends/rust.md` § Deprecated host items](../../specs/backends/rust.md#deprecated-host-items).

If sealed history contains incompatible declarations at one exact nominal
identity, no generated Rust type can preserve both frozen signatures. The
generator omits the affected retained trait methods and type closure. Existing
host source must delete or rewrite those trait items and direct generated-type
references; current implementations remain live-only. See the caveat banner
above.

## Worked example

`greeter.pkg.kio`:

```kio {variant=package}
pkg greeter;

build {
  cache "out/.kio-cache/";

  target rust {
    out "out/rust/";
    baseline v1_100;
  };
}

bridge {
  greeter;
  greeter/**;
}
```

`src/greeter.kio` declares the host capability:

```kio {file}
mod greeter;

host type String role(str);
host fn print(p0: String);
```

`src/greeter/main.kio` imports it and exports `main`:

<!--kio {file}
pkg greeter;

build {
  cache "out/.kio-cache/";

  target rust {
    out "out/rust/";
  }
}

bridge {
  greeter;
  greeter/**;
}
-->

<!--kio {harness=greeter_rust_main file placeholder="__SNIPPET__"}
mod greeter/main;

import greeter {type String; fn print}

__SNIPPET__
-->

```kio {@greeter_rust_main placeholder={"mod greeter/main;":"","import greeter {type String; fn print}":""}}
mod greeter/main;

import greeter {type String; fn print}

pub fn main() { print("hello from kio\n") }
```

Build and run:

```sh
kio build rust
```

```rust
use greeter::host::greeter::Host;

#[derive(Clone)]
struct MyHost;

impl Host for MyHost {
    type String = String;

    fn print(&self, s: Self::String) {
        print!("{s}");
    }
}

fn main() {
    let pkg = greeter::create(MyHost);
    pkg.greeter.main.main();
}
```

## Where this leads

- [`specs/backends/rust.md`](../../specs/backends/rust.md) — the full Rust backend contract.
- [`specs/backends/README.md`](../../specs/backends/README.md) — cross-cutting properties shared by every backend.
- [Getting started with the Kio tooling](../tutorials/tooling.md) — build and check a package before loading it in a host.
- [`specs/cli.md`](../../specs/cli.md) — the exact `kio build` command contract.
