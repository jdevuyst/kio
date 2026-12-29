# Higher-kinded types

Higher-kinded types let one function work with several kinds of container,
such as a box or an optional value. Instead of taking just an element type
`A`, it takes a **type constructor** `F`: a type that accepts another type.
`F[A]` then means the container type for elements of type `A`.

## Type constructors

`Box[String]` is a type you can use for a value. `Box` on its own still
needs an element type. The **kind** of a type tells you which arguments
it accepts. You can use `Box` wherever Kio expects a constructor that
takes one ordinary type.

### Reading the binders

Count the stars before the name to see how many arguments the binder accepts.

| Binder | What the caller supplies | Example of a complete type |
| --- | --- | --- |
| `[A]` | An ordinary type | `A` |
| `[*F]` | A constructor that takes one ordinary type | `F[A]` |
| `[**G]` | A constructor that takes two ordinary types | `G[A][B]` |

Kio reads the kind from the binder. Applying `A` as if it were a constructor
is a kind error. You can pass `F` itself to a declaration such as `Monad[F]`
that expects a constructor.

**Values need a complete type.** Parameters, results, nominal payloads,
annotations and members of products and sums all need complete types. For two
unary constructors `F` and `G`, use `F[A] & G[A]` or `F[A] | G[A]`.
Bare `F`, `F & G` and `F | G` still need arguments.

**A polymorphic function can itself be a value.** One or more type binders
ending in a function type give a complete type, even with
higher-kinded binders. You can use it anywhere an ordinary type fits,
including type arguments and recursive or existential payloads. It can be
anonymous or named by a transparent alias. A higher-kinded binder whose body
never reaches a function remains incomplete. Existential binders on nominal
types accept only ordinary types.

**Supply every argument of an alias.** Given `type Pair[A][B] = A & B;`,
write `Pair[String][String]`. Neither `Pair` nor `Pair[String]` supplies
both arguments. Expansion can still yield a constructor. For example, with
`type Unary[E] = Either[E];`, `Unary[String]` expands to `Either[String]`,
which still takes one type argument.

**Types and values use different operations.** `Box[A]` names a type.
Use `Box.mk` to wrap a value and `Box.get` to recover its payload. A
canonical constructor carries the value itself. Other constructors can
use a different payload shape. A backend may erase the wrapper internally.
The [host guides](../README.md#host-integrations) describe the wrappers and
conversions you see in host code.

A function with a `[*F]` parameter can work with `Box`, `List` or any other constructor that takes one ordinary type. The function can use `F[A]` without knowing which container the caller chose.

This guide explains the HKT machinery — kind annotations, type-constructor application, polymorphic nominal payloads, and multiple type arguments. The [language reference](../../specs/language.md#higher-kinded-types) defines the precise rules. The [case study](../poc/hkt.md) runs one `do` block with the `Monad` dictionaries for `Box` and `Identity`, then uses `derive` to select `Functor[Identity]`.

Assumed setup: a module whose host supplies `String` with `role(str)`,
`print: String -> .`, and `string_concat: (String & String) -> String`.
Concrete local context determines ordinary string literals; annotate a
standalone initializer such as `let suffix = "!"[String];` before its
binding boundary. See [literal inference](typechecking.md#literal-types-and-local-inference).

<!--kio {harness=module placeholder="__INSERT_CODE_HERE__"}
bridge {
  kiodoc;
}

mod kiodoc;

import macros/sequence {macro do}

host type String role(str);
host fn print(p0: String);
host fn string_concat(p0: String, p1: String) -> String;

__INSERT_CODE_HERE__
-->

## Kind annotations

The `Functor` dictionary below expects a type constructor. Its `[*F]` parameter tells you what kind of argument to supply.

```kio {@module}
pub type { Functor[*F]: [A][B] ((A -> B) & F[A]) -> F[B] }
```

`Functor[Box]` works because `Box` accepts an ordinary type, as in `Box[String]`. In `Functor[Functor]`, the inner `Functor` would have to accept `String` too. It only accepts type constructors.

## Canonical and non-canonical type constructors

In these examples, `mk` wraps the payload and `get` returns it.

**Canonical type constructors** have a payload that is exactly the type-parameter:

```kio {@module}
pub type { Box[A]: A }
```

`type { Box[A]: A; }` declares a distinct type whose payload is exactly `A`. Constructing a `Box[A]` and projecting it returns the original value; this semantic identity does not promise identical host representations. The Identity wrapper `type { Identity[A]: A; }` has the same shape.

For **non-canonical type constructors**, the payload can have a different structure.

```kio {@module}
pub type { Maybe[A]: . | A }

pub rec type { List[A]: . | (A & List[A]) }
```

Both `Maybe` and `List` take one ordinary type argument. You can supply either to `Functor`. Their `mk` and `get` members wrap and unwrap the entire payload, including the choice between the two arms of the sum.

## Lifting and projecting values

For a canonical type constructor, the constructor lifts a value into the wrapper and the projector projects it back out; the composition is the identity on the carrier. Round-trip a value through a `Box`:

```kio {@module}
pub type { Box[A]: A }

fn roundtrip[A](x: A) -> A { Box.get[A](Box.mk[A](x)) }
```

`Box.mk[A](x)` lifts `x : A` to `Box[A]`; `Box.get[A](…)` projects it back to `A`. Both members take the carrier type as a leading type-argument. The round-trip returns `x`; its execution cost depends on the backend and whether the value crosses a host interface.

```kio {@module}
pub type { Box[A]: A }

fn lift[A](x: A) -> Box[A] { Box.mk[A](x) }

fn peel[A](x: Box[A]) -> A { Box.get[A](x) }
```

## Abstract type constructors and generic code

Inside `wrap`, the compiler knows that `F` accepts one ordinary type. It cannot assume that `F` has a particular `mk` or `get` member. A caller can supply the operation that `wrap` needs in a `Pure[F]` dictionary.

```kio {@module}
pub type { Pure[*F]: [A] A -> F[A] }

// `wrap` is generic over the type constructor: it lifts `x` into
// whatever `F` the threaded `Pure[F]` instance describes.
fn wrap[*F][A](pur: Pure[F], x: A) -> F[A] { Pure.get[F](pur)[A](x) }
```

A caller builds the instance from a concrete type constructor's constructor and picks the type constructor at the call site:

```kio {@module}
pub type { Box[A]: A }

pub type { Pure[*F]: [A] A -> F[A] }

fn wrap[*F][A](pur: Pure[F], x: A) -> F[A] { Pure.get[F](pur)[A](x) }

fn box_pure() -> Pure[Box] {
  Pure.mk[Box](.[A](x) { Box.mk[A](x) });
}

pub fn main() {
  let v = wrap[Box][String](box_pure(), "hello\n"[String]);
  print(Box.get[String](v));
}
```

## Polymorphic nominal payloads — the dictionary pattern

A nominal payload may be a polymorphic function, such as
`[A][B] (F[A] & (A -> F[B])) -> F[B]`. This lets a `Functor[F]` or `Monad[F]`
value store one operation that works for every element type. A caller
projects that operation, then supplies the types and values for a particular
call.

```kio {@module}
pub type { Box[A]: A }

pub type { Monad[*F]: [A][B] (F[A] & (A -> F[B])) -> F[B] }
```

`Monad[*F]`'s payload is a polymorphic function: `[A][B]` are bound at construction time inside the lambda literal that goes into `Monad.mk`; the projector preserves the polymorphism. `Monad.get[F](monad)` yields a value whose remaining `[A][B]` polymorphism is intact, so the same instance handles every payload pair.

The polymorphic-fn payload contract (the constructor accepts any value of the
declared polymorphic function type, and the projector preserves its binders) is
shared by all backends. The [host integration guides](../README.md#host-integrations)
explain how a host constructs and uses such values.

Once a value of `Monad[F]` (or `Functor[F]`, `Applicative[F]`, …) is in hand,
callers project it with `Monad.get(monad)` and use the result as a receiver —
including as a `do` receiver. The full walkthrough — defining concrete
instances, `do` sequencing, and combinators generic over the type constructor
— is the case study [`docs/poc/hkt.md`](../poc/hkt.md).

## Monadic `do`

To use `do`, [add the macro library](using-libraries.md#the-minimal-dependency-workflow),
run `kio dep fetch` at the package root, and add
`import macros/sequence {macro do}` to the module.

A monadic `do` block supplies the bind operation it will sequence with. The
receiver must have the shape `[A][B] (F[A] & (A -> F[B])) -> F[B]`. It is an
ordinary function value, so the projected operation from a first-class
`Monad[F]` dictionary works directly:

```kio {@module}
pub type { Monad[*F]: [A][B] (F[A] & (A -> F[B])) -> F[B] }

pub type { Pure[*F]: [A] A -> F[A] }

fn pipeline[*F](monad: Monad[F], pur: Pure[F], seed: F[String]) -> F[String] {
  do (Monad.get(monad)) {
    let prefix <- seed;
    let suffix = "!"[String];
    let combined <- Pure.get(pur)(string_concat(prefix, suffix));
    Pure.get(pur)(string_concat(combined, "\n"));
  };
}
```

`let prefix <- seed; rest` becomes
`Monad.get(monad)(seed, .(prefix) { rest })`. The later bind is folded the
same way. By contrast, `let suffix = "!"[String];` is a normal lexical `let`; it does
not invoke bind. A unit-discarding expression statement becomes a bind whose
continuation ignores the unit payload, and the final expression must already
produce `F[_]`.

The block carries no ambient `pure` operation. Lifting is explicit through
`Pure.get(pur)`, which is why the generic body threads both dictionaries. The
receiver's declared shape connects each `F[A]` expression to its continuation
parameter type; the sequence becomes ordinary nested bind calls, and the `do`
call is gone before Kio'. The supplied receiver expression is evaluated exactly
once, even when the block contains no bind steps; each step uses that same
bind value. Its carrier must be determined by ordinary call and header
information, not inferred from the block body. For an ordinary scoped
computation, use the distinct
imported `scope { ... }` form, which has no monadic receiver or `<-` statements.

## Multi-arity type constructors

`Either` takes two ordinary type arguments, `E` and `A`. The `[**F]` parameter of `Bifunctor` accepts a constructor like `Either`. The dictionary uses `F[A][C]` to apply it to two types.

```kio {@module}
pub type { Either[E][A]: E | A }

pub type { Bifunctor[**F]: [A][B][C][D] ((A -> B) & (C -> D) & F[A][C]) -> F[B][D] }
```

**Partial application.** Supplying `String` for `E` leaves `A` open. `Either[String]` now takes one ordinary type, so it fits the `[*F]` parameter of `Monad`. A transparent alias still needs every argument it declares.

<!--kio {harness=partial_application placeholder="__SNIPPET__"}
bridge {
  kiodoc;
}

mod kiodoc;

host type String role(str);

pub type { Either[E][A]: E | A; }
pub type { Monad[*F]: [A][B] (F[A] & (A -> F[B])) -> F[B]; }

__SNIPPET__
-->

```kio {@partial_application}
// Either[String] fixes the error type and leaves the success type open.
fn keep_either_string_monad(m: Monad[Either[String]]) -> Monad[Either[String]] { m }
```

Arguments fill parameters from left to right. To fix `A` and leave `E` open, you can declare a nominal wrapper with the parameters in the opposite order.

## Language boundaries

- **No anonymous type-level functions.** You cannot write a function at the type level to rearrange arguments or skip a parameter.
- **Binder kinds are fixed.** `[*F]` allows `F[A]` for every ordinary type `A`. You cannot pass `Functor` for `F` because `Functor[String]`, for example, is invalid. Adding stars only increases the number of ordinary types `F` takes.
- **Conversions are explicit.** A constructor or projector crosses one nominal boundary. A function of type `Box[A] -> Box[B]` is still distinct from `A -> B`: an adapter must wrap its input, call the original function, and unwrap its result. Products and sums likewise need explicit conversion of their relevant components. For an abstract `F`, supply the required conversion operations as dictionary values.
