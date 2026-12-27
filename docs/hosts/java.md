# Hosting Kio in Java

**Host API stability:** `evolving`

Status policy: [Host API stability](../../specs/backends/README.md#host-api-stability).

You'll compile a Kio package to Java, supply the operations it needs
from the host, and call its exports. See the
[Java backend specification](../../specs/backends/java.md) for the complete interface.

> **Known host-source compatibility caveat.** Removing a nullary bridged
> `host type` removes its package-root generic argument and changes retained
> signatures that depended on the selected Java type to use a deprecated
> declaration-owned carrier. Existing host source must drop that generic
> selection and delete or rewrite dependent method and adapter overrides. Java
> has no optional or default type argument that can preserve those spellings
> without imposing a current-host selection. See the Java contract's
> [host-type removal section](../../specs/backends/java.md#host-type-removal-cannot-preserve-generic-arity).
> When retained signatures require incompatible epochs of one exact nominal
> declaration, Java omits the affected methods and types; existing host source
> must delete or rewrite their overrides and generated-type references. See
> the contract's
> [incompatible-retained-epochs section](../../specs/backends/java.md#incompatible-retained-declaration-epochs-are-not-source-stable-on-java).

## The build target

The concrete generation baseline is `v21`. Write `baseline v21`
to keep that compatibility contract across compiler upgrades, or `baseline latest`
to follow the compiler's newest baseline. If you omit the field, `kio fmt`
pins the newest baseline by writing its concrete name. See
[baseline selection](../../specs/package.md#per-target-keys) for the shared rules.

A package emits to Java by declaring a `java` target in `<pkg>.pkg.kio`:

```kio {variant=package}
pkg greeter;

build {
  cache "out/.kio-cache/";

  target java {
    out "out/java/";
    baseline v21;
  };
}

bridge {
  greeter;
  greeter/**;
}
```

Run `kio build java` and open `out/java/pom.xml` as a Maven project.
The Java package name defaults to the Kio package name, with a trailing underscore for Java
reserved words (`pkg class` → `package class_;`). To place the classes under
`com.acme.greeter`, set `naming { package "com.acme.greeter" }` on the target.

```text
out/java/
├── pom.xml
└── src/main/java/greeter/
    ├── Greeter.java       — the factory and functions your app can call
    ├── GreeterHost.java   — interfaces your app implements
    ├── Shapes.java        — types for arguments and results
    └── KioRuntime.java    — the package's internal runtime
```

Start with `Greeter.java`. Its Javadoc links to the host interface and
the factory. Implement the required interfaces in your own project.
For packages that need no host, call the no-argument `create()` instead.

Run `mvn -f out/java/pom.xml package` to build
`out/java/target/greeter-0.0.0.jar` for the host's classpath.
If you use a multi-module Maven build, include `out/java` as a module
and declare the dependency in your application's POM.

```xml
<dependency>
  <groupId>greeter</groupId>
  <artifactId>greeter</artifactId>
  <version>0.0.0</version>
</dependency>
```

Keep the generated project outside the application's source roots so
the application compiles against the library only once. If your build
references the generated sources directly, point its source root at
`out/java/src/main/java`. The JAR always goes under `out/java/target/`,
even when the Java package is named `target`.

For `pkg greeter`, the default Maven coordinates are `greeter:greeter:0.0.0`.
For `pkg con`, import `con_.ConPackage` and use Maven coordinates
`con_:con_:0.0.0` so the source and repository paths work on Windows.
Set `naming { artifact "acme-greeter" }` to get `greeter:acme-greeter:0.0.0`
and `acme-greeter-0.0.0.jar`. The source import stays `greeter.Greeter`.
For `pkg java`, import `java_.Java`. The JVM reserves packages rooted at
`java`. If you explicitly choose one, Kio emits it and warns that an
ordinary Java application cannot load its classes.

The emitted source targets Java 21+ and uses only the standard library.
Choose distinct Maven coordinates and Java package names where your host
would otherwise resolve the same dependency or class name. For
`pkg greeter`, the setting `naming { package "com.acme.billing" }` gives
the import `com.acme.billing.Greeter`. Call `Greeter.create(host)` after
importing it.
See the [package and handle rules](../../specs/backends/java.md#output-layout).

### Building the sources yourself

With `output source` on the `java` target, Kio omits `pom.xml` and writes
the four files directly under `out/java/greeter/`. Add `out/java` to your
build's Java source roots and compile the files together. The Java import
stays `greeter.Greeter`. Your build chooses the archive name and where to
publish it.

Maven's default scan skips directories such as `CVS` and `_darcs`. If your
package name contains one of these components, use Kio's generated Maven
project or pass the four source files directly to `javac`.

## Loading the package

### 1. Compile the generated source

If you already built the JAR with Maven, put it on your classpath and
skip to step 2. To compile the same sources with `javac`, use the path
below for the default package layout. For `output source`, use
`out/java/greeter/*.java` instead.

```sh
javac -parameters -d classes out/java/src/main/java/greeter/*.java
```

The Maven build and the direct `-parameters` option preserve callable parameter
names in the compiled API. For example, the Kio parameter `protected` appears
as `protected_` in Java. A parameter already named `protected_` keeps that
spelling and the keyword becomes `protected__`. Compiling loads nothing
and calls no host functions.

### 2. Implement the host contract

`GreeterHost` exposes a typed provider for each callable source module. Its
provider interface declares that module's host methods and role adapters. The
host returns the provider from the corresponding getter. For a module
`greeter` declaring `print`:

```kio {variant=module}
mod greeter;

host type String role(str);

host fn print(p0: String);
```

```java
import greeter.GreeterHost;

final class Stdout implements GreeterHost<String>, GreeterHost.Greeter<String> {
  @Override public GreeterHost.Greeter<String> greeter() { return this; }
  @Override public String stringFromKio(String value) {
    return value;
  }

  @Override public String stringToKio(String value) {
    return value;
  }

  @Override public void print(String text) {
    System.out.print(text);
  }
}
```

The factory reads each callable owner getter once in source-module order
before package initialization and retains the returned provider for calls and
callbacks. The `String` argument is this host's selection for the exact
`greeter.String` declaration. The two declaration-keyed adapters translate
that selected type to and from the runtime's private role value. The compiler
checks the whole contract: a missing or mistyped function or adapter is a
compile error, not a runtime surprise. Ordinary Java interface override
checking applies equally to host functions and declaration adapters.

### 3. Instantiate and invoke

```java
import greeter.Greeter;

Greeter<String> pkg = Greeter.create(new Stdout());
pkg.greeter.main.main();
```

The returned handle follows the source module tree. For example,
`pkg.greeter.main.main()` calls the exported function `main` in
`greeter/main`. A public newtype named `Native_token` in that module is
`Shapes.Greeter.Main.NativeToken`. Its Java type owns its public operations.

## Looking up a contact

The package accepts a contact ID and returns a contact or `Not_found`.
The contact's name and email cross the Java boundary together as a
`Product`. Each field retains its own nominal type.

In a separate directory, save the module below as `src/contacts.kio`.
For `contacts.pkg.kio`, copy the [build target example](#the-build-target),
change `pkg greeter;` to `pkg contacts;` and replace the bridge with
`bridge { contacts }`.
Run `kio build java`. Save the Java program below as `Host.java` and
compile it with `javac -parameters -d . out/java/src/main/java/contacts/*.java Host.java`.
Run it with `java Host`.

<!-- contacts-source -->
```kio {variant=module}
mod contacts;

host type Text role(str);

pub type { Contact_id: Text; Name: Text; Email: Text; Not_found: . }

pub type Contact = Name & Email;

host fn lookup(id: Contact_id) -> Contact | Not_found;

pub fn find_contact(id: Contact_id) -> Contact | Not_found { lookup(id) }
```

The host chooses `String` for `Text`. Importing the generated contact types
makes the exact lookup signature visible. The `Contact` view constructs the
product and reads its named fields. A Java record pattern selects each result arm.

<!-- contacts-host -->
```java
import contacts.ContactsHost;
import contacts.Shapes.Contacts.Contact;
import contacts.Shapes.Contacts.ContactId;
import contacts.Shapes.Contacts.Email;
import contacts.Shapes.Contacts.Name;
import contacts.Shapes.Contacts.NotFound;
import contacts.Shapes.Left;
import contacts.Shapes.Product;
import contacts.Shapes.Right;
import contacts.Shapes.Sum;

public final class Host implements ContactsHost<String>, ContactsHost.Contacts<String> {
  public ContactsHost.Contacts<String> contacts() { return this; }
  public String textFromKio(String value) { return value; }
  public String textToKio(String value) { return value; }

  public Sum<Product<Name<String>, Email<String>>, NotFound<String>> lookup(ContactId<String> id) {
    if (id.value().equals("1")) {
      return new Left<>(Contact.of("Ada", "ada@example.test"));
    }
    return new Right<>(new NotFound<>());
  }

  public static void main(String[] args) {
    var api = contacts.Contacts.create(new Host()).contacts;
    for (var key : new String[] {"1", "0"}) {
      var contact = api.findContact(new ContactId<>(key));
      var message = switch (contact) {
        case Left(var row) -> {
          var person = new Contact<>(row);
          yield person.name() + " <" + person.email() + ">";
        }
        case Right(var missing) -> "Contact not found";
      };
      System.out.println(message);
    }
  }
}
```

In the generated Java source, `Contact.of(name, email)` uses the same names as the row accessors. An IDE can show these names beside the two string arguments.

## Worked example

`greeter.pkg.kio`:

```kio {variant=package}
pkg greeter;

build {
  cache "out/.kio-cache/";

  target java {
    out "out/java/";
    baseline v21;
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

  target java {
    out "out/java/";
  }
}

bridge {
  greeter;
  greeter/**;
}
-->

<!--kio {harness=greeter_java_main file placeholder="__SNIPPET__"}
mod greeter/main;

import greeter {fn print}

__SNIPPET__
-->

```kio {@greeter_java_main placeholder={"mod greeter/main;":"","import greeter {fn print}":""}}
mod greeter/main;

import greeter {fn print}

pub fn main() { print("hello from kio\n") }
```

Java host (`Main.java`):

```java
import greeter.Greeter;
import greeter.GreeterHost;

final class Stdout implements GreeterHost<String>, GreeterHost.Greeter<String> {
  @Override public GreeterHost.Greeter<String> greeter() { return this; }
  @Override public String stringFromKio(String value) {
    return value;
  }

  @Override public String stringToKio(String value) {
    return value;
  }

  @Override public void print(String text) {
    System.out.print(text);
  }
}

public final class Main {
  public static void main(String[] args) {
    Greeter<String> pkg = Greeter.create(new Stdout());
    pkg.greeter.main.main();
  }
}
```

```sh
kio build java
javac -parameters -d classes out/java/src/main/java/greeter/*.java Main.java
java -cp classes Main
```

Running the host prints:

```text
hello from kio
```

When a sealed package signature removes a host function whose frozen type
closure is representable, its Java method stays as a deprecated throwing
default for source compatibility but is absent from
live dispatch. A removed host type instead leaves the package's current generic
parameter list: deprecated declaration-owned `Shapes` types keep frozen
method signatures nameable without making the binding mandatory. Removed
role-bearing declarations also retain throwing default role adapters. Source that explicitly supplied the removed generic type
argument must drop it; an old method or adapter override using the selected
Java type must be deleted or rewritten against the declaration-owned carrier.
Every history-only public support declaration and member is deprecated too,
while any identity also reached by live code remains live and nondeprecated.
Package execution never calls retained adapters or methods.

If sealed history contains incompatible declarations at one exact nominal
identity, no generated Java type can preserve both frozen signatures. The
generator omits the affected retained methods and type closure. Existing host
source must delete or rewrite their overrides and direct generated-type
references; current hosts remain live-only. See the caveat banner above.

## FFI shapes at a glance

Keep shared tuple fields and nested Kio data unchanged while a retained
value or closure can still use them, even after a call returns. Construct a
changed tuple instead. A host-managed mutable `Box` may change through its
declared `get` and `set` host functions while the tuple keeps the same box.
See [shared data stays unchanged](../../specs/backends/README.md#10-shared-data-stays-unchanged).

Supply values matching their declared types, including values transported
through generic or opaque storage. Java's static types and required casts are
not a recursive runtime validation guarantee. See
[host values satisfy their declared types](../../specs/backends/README.md#11-host-values-satisfy-their-declared-types).

Each nullary host-type declaration is an independent generic parameter on the
generated host, package handle, factory, namespaces, shapes, callbacks, and
newtype carriers that use it. The generated declaration shows the source
type name, such as `Text`. When a name would shadow a native Java type,
the declaration includes its owner, such as `ContactsString` for a Kio
type named `contacts.String`. You select the concrete Java type. For a
role-bearing declaration such as `Text`, implement `textFromKio` on its
provider to turn the canonical Kio role value into your selected Java value.
Implement `textToKio` for the reverse direction. Roleless and parameterized
host declarations have no such adapter obligations. Parameterized storage
uses its declaration-owned helper.
The role fixes only the private adapter-side value (`String`, `Boolean`, boxed
numeric types, or `java.math.BigInteger`); it does not merge declarations.
Two declarations may select the same Java class and still remain separate
generic positions.

Literal construction and Boolean tests must succeed without side effects
for every valid input. For example, if Kio already knows a condition is
false, it can skip the calls that construct and test that Boolean.

A Kio literal reaches one of these bindings only when the literal's lexical
category is admitted by that exact declaration's role. An explicit literal
annotation or concrete local context selects the declaration. Selection cannot
change the literal's category, and a roleless declaration
has no matching literal. Java then receives the value through the same
declaration-keyed adapter pair; no separate literal representation is exposed.

For a result of type `A & B & C`, import `Shapes.Product` from the generated
package and write `var fields = Product.asTuple3(result);`. Read the
fields in order with `fields.item1()`, `fields.item2()` and
`fields.item3()`. Build a product with `Product.of(a, b, c)`. Pass the
product itself to the package.

The result is a `Product<A, Product<B, C>>` record. Its `left()` method
gives you the first value and `right()` gives you the whole remaining pair.
Every product width above two in the public interface has a tuple view.
If you use the three-field view on four values, `item3()` gives you
the last pair. A product in the first position also stays together.

For more than 255 fields, pass the first 254 values to `Product.of`
individually and group the rest into one product. For example, the last
argument for 256 fields is `new Product<>(field255, field256)`.
The tuple view still has `item255()` and `item256()`.

Sums use the sealed `Shapes.Sum<A, B>` interface with
`Shapes.Left<A, B>` and `Shapes.Right<A, B>` records. Both variants keep
both type arguments, even when only one payload is present.

Function values use `Shapes.Fn1<A, R>`: a lambda receives one domain value
and returns one result. For a Unit domain or result, use `Shapes.Unit`.
Named methods preserve the source's parameter groups instead:
`first(x: A, y: B)` has two Java parameters, while
`second(pair: A & B)` has one product parameter. A named Unit parameter
is omitted and a named Unit return is `void`; a generic parameter selected
as Unit still takes a value.

For a method with more than 254 reference parameters, use its argument
builder. For example, suppose the Kio module `testapi/main` exports a
255-argument function called `select`. Use
`pkg.testapi.main.selectArguments()` and store the builder in `args`.
Call `args._0(value)`
through `args._254(value)` with the corresponding values, then call
`pkg.testapi.main.select(args.build())`. The builder already knows the
types supplied when you created `pkg`. A host implementing a method that
wide receives one argument object, such as `Shapes.SelectArguments<Integer>`
for 255 integer slots. Read the first slot with `_0()`.

Declaration-owned types follow their source modules under `Shapes`.
For example, import `yourpackage.Shapes.Contacts.ContactId` to refer to
`contacts.Contact_id` as `ContactId` in Java. Construct an ID with
`new ContactId<>("1")` and read its text with `id.value()`.
A nullary newtype owns its carrier class; a parameterized declaration owns
its constructor-marker interface at that same readable path.

An unsaturated nominal constructor therefore uses a marker such as
`Shapes.Api.Box`.
Applying it uses `Shapes.Apply1<F, A>`; additional arguments nest another
`Apply1` around that index. Concrete and generic uses have the same type,
so passing a product, sum or callable through your opaque host container
does not require a payload conversion. A host declaration's own
`Shapes.Api.Box.Storage.fromNative` and `toNative` helpers store and
retrieve host-owned storage at that exact index. There is no general
`Apply1` payload operation.

You can keep a reference to a module. For example, if `pkg` has type
`Naming`, the field `pkg.myApi` for module `my_api` has type
`Naming.MyApi`. For a nested module such as `my_api/search`, the field
`pkg.myApi.search` has type `Naming.MyApi.Search`.

Classes competing for the same spelling receive distinct names even on
case-insensitive filesystems. A module named `product` can own `Shapes.Product`
with the structural carrier at `Shapes.Product_`, or an earlier structural
carrier can keep `Shapes.Product` with the module at `Shapes.Product_`.
The compiler shortens a long leaf within its source owner when the native
classfile limit permits. A host type named `Storage` uses `KioStorage` for
its storage helper. The usual spelling for the root module `java` is `pkg.java_`.
See [Item naming](../../specs/backends/java.md#item-naming) for name
allocation and classfile limits. Provider interface
names also account for case-insensitive classfile collisions and the complete
classfile filename limit; getter and method names remain case-sensitive.

Java reserves `native`, so call a Kio function with that name as
`api.native_()`. If another declaration already owns `native_`, use
`api.native__()`. The same rule applies to module fields, provider
getters and the methods you implement on a provider.

A Kio function can share a name with a method Java inherits from `Object`.
For example, call a zero-argument `get_class` as `api.getClass_()`.
The extra underscore leaves Java’s `api.getClass()` available. A function
that takes an argument can use `api.getClass(value)` directly. If another
function already has the suffixed name, look for the next free spelling,
such as `getClass__()`.

A public nullary newtype owns a Java class. Construct it with
`new ContactId<>(key)` when its constructor is public. Read its payload
with `id.value()` when its projector is public. An opaque type can still
be passed to the package and returned to the host.

A statically Unit payload uses a zero-argument constructor, as in
`new NotFound<>()`. A type parameter instantiated with Unit still takes the
explicit Unit value.

A parameterized declaration owns a marker with typed static operations.
For a declaration `Box[A]` with both members public, `Box.of(payload)`
creates an exact `Shapes.Apply1` value and `Box.value(box)` reads it.
An existential projector returns a typed callable. Advance its result type
and apply a polymorphic continuation to open the hidden payload.

For `pub fn id[Payload](value: Payload) -> Payload`, the package method is
`<Payload> Payload id(Payload value)`. Java can infer the argument in
`api.id(value)`, or you can specify it in `api.<String>id(value)`. When a
source name conflicts with an enclosing type parameter or a required Java
name, the method's parameter takes an underscore suffix.

A first-class callable with its own type binder implements a generated
interface with one generic `advance()` method. Select the binder with
Java's ordinary method type-argument syntax, then use the returned value;
another binder requires another advance. A host implements such an interface
with an anonymous class, since Java lambdas cannot implement generic methods.
Advancing a type stage and calling a returned function are distinct
operations, so keep each stage's host effects at the operation that owns them.

For a function `relay(value: [A] A -> A)` that first exposes this callback,
implement `Shapes.Callbacks.RelayValue`. Its anonymous class overrides
`public <A> Shapes.Fn1<A, A> advance()` and returns `value -> value`.
Calling `identity.<String>advance().apply("hello")` selects the binder and
then invokes the returned function. Another operation using the same shape
accepts the same interface, even inside an opaque host container. Captured
types are ordinary Java type arguments. The naming reference covers shared
contexts and sealed names. [Java item naming](../../specs/backends/java.md#item-naming)

For a `Dictionary[*F]` whose payload is `[A] (A -> A) -> [B] B -> B`,
the outer callback is `Shapes.Callbacks.DictionaryPayload<R>` and its
independent result callback is `Shapes.Callbacks.DictionaryPayloadResult`.
Implement `DictionaryPayload<DictionaryPayloadResult>`, pass it to
`Dictionary.<Box>of(callback)`, and read it with `Dictionary.value(dict)`.
Both directions preserve the same callback instance.

An existential projector returns the declared type stages and continuation
stage after accepting its receiver. Its continuation receives the hidden
payload without exposing the hidden type to the caller. That callable uses
the same one-domain rule, including an explicit `Shapes.Unit`.

See [`specs/backends/java.md`](../../specs/backends/java.md) for the full
boundary contract and [`specs/backends/README.md`](../../specs/backends/README.md)
for cross-cutting rules shared by every backend.
