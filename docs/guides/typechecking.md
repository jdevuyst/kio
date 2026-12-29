# Understanding typechecking

Kio checks how pieces of a program fit together before they run. A type such
as `Int -> String` describes a function's input and output; `[A] A -> A`
describes one function that works for any type `A`. You can pass these
functions as values, put them in data structures, and compose them without
giving up static checking.

This guide explains where Kio can fill in types and where it needs your help.
It follows the [language tutorial](../tutorials/language.md); no type-theory
background is required. The examples assume host-provided `Int`, `String`,
and `Bool` types. The host supplies their operations too.

<!--kio {harness=types placeholder="__EXAMPLE__"}
bridge {
  kiodoc;
}

mod kiodoc;

host type Int role(i32);
host type String role(str);
host type Bool role(bool);

__EXAMPLE__
-->

<!--kio {harness=branches placeholder="__EXAMPLE__"}
bridge {
  kiodoc;
}

mod kiodoc;

import macros/types { type Bool }
import macros/control { macro if }
import macros/match {macro match}
import macros/sequence {macro do}
import macros/spine_macros {macro widen_sum}

host type Int role(i32);
host type String role(str);

__EXAMPLE__
-->

## What the rules are trying to achieve

In the [language tutorial](../tutorials/language.md#inline-functions),
`y` is an `Int` and `print` expects a `String`. Kio rejects `print(y)` before
the program runs. It accepts `print(int_to_string(y))` because the declared
result of `int_to_string` is `String`. That's **static typing**.

**Type safety** is what lets `print` rely on receiving a `String` when the
program runs. The host implements `int_to_string`, so this guarantee depends
on the host [returning a value of the declared type](../../specs/backends/README.md#11-host-values-satisfy-their-declared-types).
A JavaScript implementation that returns `"0"` for `42` meets that type
requirement and still gives the wrong answer.

Kio balances reusable abstractions with predictable, local reasoning:

- **Catch incompatible combinations.** Kio checks each argument against
  the corresponding parameter type, including in calls to the host.
- **Keep checking decidable.** Type inference is a bounded process, not a
  search for arbitrary conversions or a proof about the whole program.
- **Make interfaces readable.** A named function declares its contract.
  Callers use that contract, not guesses drawn from the function's body.
- **Avoid unnecessary repetition.** An argument, result position, or nearby
  call can already provide the type a lambda or generic call needs.

These goals explain why Kio has useful inference without trying to infer every
annotation. They also support [open-world compilation](open-world.md): adding
unrelated declarations to a dependency's module body does not change an
existing consumer's meaning.

## Types can come from either direction

Sometimes the expression tells Kio its type. In `identity(number)`, the
argument fixes `A` as `Int`:

```kio {@types}
fn identity[A](value: A) -> A { value }

fn keep_number(number: Int) -> Int { identity(number) }
```

You could spell the call `identity[Int](number)`, but there is no need here.
An explicit `_` type argument likewise asks Kio to fill that slot; it is not
a request to search for a value.

In the other direction, a position can tell an expression what type it needs.
The return type below supplies `Int -> Int`, so the lambda need not repeat
its parameter type:

```kio {@types}
fn identity_function() -> Int -> Int {
  .(value) { value };
}
```

These directions are often called *synthesis* (finding an expression's type)
and *checking* (checking it against an expected type). You need not memorize
those terms; ask which part of the source supplies the missing information.

### Arguments of one call can help each other

Information is not limited to the argument immediately to the left:

```kio {@types}
fn apply[A][B](f: A -> B, value: A) -> B { f(value) }

fn keep_number(number: Int) -> Int {
  apply(.(value) { value }, number);
}
```

`number` fixes `A`, and the function's return position fixes `B`. Together
they give the lambda its expected `Int -> Int` type.

Calls are **connected** here when a call is nested within another call's
argument and its unfinished result type participates in checking that argument.
This can extend through several nested calls. It does not allow later uses to
infer an earlier local binding or sequence action's missing type. For example:

```kio {@types}
fn make_identity[A]() -> A -> A {
  .(value) { value };
}

fn apply[A][B](f: A -> B, value: A) -> B { f(value) }

fn nested(number: Int) -> Int { apply(make_identity(), number) }
```

Here the outer call's argument and result information can determine the inner
factory's `A`. By contrast, two calls appearing in the same function are not
automatically connected. An already completed inner call contributes only its
finished type; Kio does not reconsider its body. Lambda bodies still follow
their own rules, and macro inputs must also satisfy the
[pre-expansion boundary](#macros-need-input-descriptions-before-they-expand).

This is local cooperation between expressions you wrote, not a search through
other functions or a whole-program inference pass.

A lambda called immediately can also take missing parameter types from that
same call's arguments:

```kio {@types}
fn immediate(number: Int) -> Int {
  .(value) { value }(number);
}
```

Here `number` supplies the parameter type directly. This does not look through
a separate binding or use the lambda body to guess it.

## Type inference between block clauses

A block clause is a local binding or expression separated from the next by
`;`. The useful rule is source-first checking, not a special privilege of
`let`: later clauses cannot supply missing types for an earlier clause's
source. An earlier clause can use its own annotation or required type.
Sequence blocks also have shared bind-call constraints, as explained below;
semicolons do not ban all sharing of type information.

### Local bindings

Kio finishes a `let` right-hand side before examining the following code.
This example is rejected even though the later call seems to explain what
`value` should be:

```kio {@types check_exit_code=14}
fn too_late(number: Int) -> Int {
  let f = .(value) { value };
  f(number);
}
```

The unannotated lambda has neither an expected function type nor annotated
parameters. Its body does not invent a type for `value`, and the later use of
`f` cannot send information back across the binding. Give the binding its
contract instead:

```kio {@types}
fn explicit_boundary(number: Int) -> Int {
  let .(f: Int -> Int) = .(value) { value };
  f(number);
}
```

Alternatively, write `.(value: Int) { value }` on the right-hand side. Once
the parameter is known, an ordinary lambda can infer its result from its body.
Unlike a named `fn`, an omitted lambda result does **not** default to unit.

A complete binding annotation can also solve a generic factory's result:

```kio {@types}
fn make_identity[A]() -> A -> A {
  .(value) { value };
}

fn use_factory(number: Int) -> Int { let .(f: Int -> Int) = make_identity(); f(number) }
```

Without that annotation, `make_identity()` has no information that selects
`A`. A later `f(number)` cannot supply it. An explicit type argument at the
factory call is another way to select `A`.

Partial patterns have a deliberate limit. In `let .(first: Int, second) = e;`,
the annotation does not describe the whole product, so `e` must determine
its own type first. The annotated leaves are checked afterward. Annotate the
whole pattern if its right-hand side needs that expected type.

### Expression blocks: separators and the final value

An **expression block**, such as a function body, runs local bindings and
expressions and yields its final expression's value.
Only the final expression of an expression block receives the block's expected
type. Earlier expression clauses must produce unit (`.`); use `let _ = e;`
when you deliberately discard a non-unit result. A trailing semicolon does
not discard the final value or change its type: `;` is a separator.
Earlier clauses, whether bindings or expressions, finish typechecking without
help from later clauses. In this sense, type inference does not travel backward
over semicolons in an expression block.
For example, `{ let value = number; value; }` has the same final value as
`{ let value = number; value }`. It is a clause's position and form, not the
presence of a semicolon after it, that determines whether it is a binding,
an earlier expression, or the final result.

This makes a completed binding a useful checkpoint. Moving an expression
into a separate unannotated binding can remove context it previously received
from an enclosing call. When that matters, write the contract at the new
boundary rather than relying on later uses to reconstruct it.

### Sequence blocks: each binding has its own input boundary

[Add the macro library](using-libraries.md#the-minimal-dependency-workflow),
run `kio dep fetch` at the package root, and bring in the `do` macro with
`import macros/sequence {macro do}`.

In a **sequence block**, semicolons separate clauses. The supplied bind
function connects an action of type `F[A]` to a continuation receiving
its payload `A`.

```kio {@branches}
fn sequence_example[*F] (
  , bind: [A][B] (F[A] & (A -> F[B])) -> F[B]
  , source: F[Int]
  , finish: Int -> F[String]
  ) -> F[String] {
  do (bind) { let value <- source; finish(value) };
}
```

`source` supplies the payload type `Int` before later clauses use `value`.
The later `finish(value)` does not infer that earlier payload backward. A
complete pattern annotation, such as `let .(value: Int) <- source;`, can guide
the source at its own binding. Ordinary `let ... = ...` clauses keep their
ordinary binding rules and do not invoke bind.

Sequence blocks become nested bind calls, so those calls still share carrier
and result-type constraints. For example, the expected block result can guide
the bind's result type. This does not permit a later use of `value` to choose
the earlier action's payload type: that source-first boundary remains in place.

An earlier unbound expression must produce `F[.]`; write `let _ <- action;`
to discard an action's non-unit payload deliberately. The final expression
instead supplies the block's `F[R]` result. Its trailing `;` does not add
another bind, discard that result, or insert a lift. Within each source
expression, nested calls still cooperate under the ordinary call rules.
See [monadic `do`](higher-kinded-types.md#monadic-do) for the supplied bind
function and carrier type.

Semicolons are not a universal inference barrier for every kind of block.
A **product block**, such as the collection of clauses supplied to `match`,
provides separate values to the macro; their result types can cooperate
according to its public contract. It is not an expression or sequence block's
chain of local bindings and earlier expressions.

## Polymorphism is written, not invented

An unannotated binding preserves an existing polymorphic type:

```kio {@types}
fn identity[A](value: A) -> A { value }

fn keep_both(number: Int, text: String) -> Int & String { let f = identity; (f(number), f(text)) }
```

Here `f` remains usable at different types because `identity` already declares
`[A]`. Kio does not turn the earlier untyped lambda into a generic function by
inventing a type parameter. An explicitly typed polymorphic binding is another
option:

```kio {@types}
fn keep_both(number: Int, text: String) -> Int & String {
  let .(f: [A] A -> A) = .[A](value) { value };
  (f(number), f(text));
}
```

Generic functions can themselves be arguments and results. Kio keeps the
written placement of type parameters: a function accepting a generic function
is not interchangeable with one whose caller chooses a single type for that
argument. See [higher-kinded types](higher-kinded-types.md) for abstractions
that also take type constructors such as a collection type.

## Alternatives agree on one result

For these examples, use `import macros/types {type Bool}` and `import macros/control {macro if}`
and `import macros/spine_macros {macro widen_sum}`.
The condition must have the imported `Bool` type. See the
[macro library setup](using-libraries.md#the-macro-library) for the bridge
entry or how to use an existing Boolean type.

The library's `if` relates the results of both branches. Neither branch wins
just because it appears first. The surrounding expected result can guide
both, or an independently determined branch can supply the common result.
A concrete expected branch result can determine a scalar literal's carrier;
if the shared local constraints remain unresolved, annotate that literal.
If they disagree, Kio does not silently invent a sum type:

```kio {@branches check_exit_code=14}
fn disagree(flag: Bool, number: Int, text: String) {
  let result = if (flag) { number } else { text };
  ();
}
```

If a sum is what you intend, declare it and construct the alternatives:

```kio {@branches}
fn either_value(flag: Bool, number: Int, text: String) -> Int | String {
  if (flag) { number.>widen_sum } else { text.>widen_sum };
}
```

The condition is checked before the branch results; those results do not infer
the condition's type backward. At runtime only the selected branch runs.

These are library-defined macros, not special meanings attached to the
names `if` or `match`. Their public types and declared elaboration rules
determine how their arguments cooperate. The same applies to imported `do`:
each action determines its payload before the following binding uses it;
later uses do not infer an earlier action backward. See
[higher-kinded types](higher-kinded-types.md) for sequencing.

### Inferring a match result

Add `import macros/match {macro match}` to use `match` from the same
[macro library](using-libraries.md#the-minimal-dependency-workflow).

`match` follows the same common-result rule. Its clause parameters first
identify the input branches; the clause results then agree on one output type.
That output can be a function, as in this example:

```kio {@branches}
type Int_fn = Int -> Int;

fn identity[A](value: A) -> A { value }

fn text_handler(_text: String) -> Int_fn { identity[Int] }

fn apply_selected(source: Int | String, value: Int) -> Int {
  let selected =
    match (source) {
      .(_number: Int) { identity[_] };
      text_handler;
    };
  selected(value);
}
```

`identity[_]` asks Kio to choose the identity function's type argument without
applying it to a value. The already typed `text_handler` returns `Int_fn`, so
the other clause must also return `Int -> Int`: its `_` is filled as `Int`.
The match therefore selects an identity function, which `selected(value)`
then calls.

Swapping these two clauses still infers `Int_fn`. No clause gets priority in
choosing the common result. Clause order does affect which overlapping clause
handles a branch and whether a later clause is unreachable; these two clauses
handle distinct input types. See [matching a sum](sums.md#matching-a-sum).

The later `selected(value)` call does not provide the missing type: Kio must
finish the `let` initializer before it reaches that call. If neither clause
determines the result, give the binding a complete annotation such as
`let .(selected: Int_fn) = match (source) { clauses };`, or return the match
directly from a function whose return type supplies the result. If clause
results disagree, choose the intended common type and construct it in each
clause; Kio does not automatically combine incompatible results into a sum.

<!-- markdownlint-disable-next-line MD033 -->
<a id="macros-need-input-descriptions-before-they-expand"></a>

## Macros need input descriptions before they expand

A macro constructs code at compile time. Some macros, including
`if` and `match`, exchange type information with callback bodies: their
declarations use `impl(fills)`. They can use the types and structure already
available at the call, but cannot ask the compiler to enter an unfinished
argument body to find information they need to expand. Ordinary `impl`
macros instead receive arguments whose checking is already complete.
The distinction can matter to callers, not just library authors.

In a chain such as `macro_name[A](input)[B](other)`, later arguments can
help determine earlier types through the macro's declared type. The compiler
checks that whole chain before running the implementation; grouping does not
force an early expansion. The expansion cannot justify an otherwise invalid
input. A call on an ordinary function returned by the generated code remains
a normal function call, rather than another input to the macro. Binding the
result with `let` ends the connection. See
[call stages](../tutorials/language.md#calls-have-stages).

Computed arguments must have determined types before the expansion starts.
The call's outside expected result and already known sibling arguments can
help determine them through the macro's public type. The implementation's
later choices cannot. A declared generic parameter still counts as known:
`Box[A]` inside a function declaring `A` is different from a factory call whose
type argument has not been chosen. Supply an explicit type argument or a
complete binding annotation when the call otherwise lacks that information.
Adding an unannotated binding alone does not supply it.

For example, suppose an ordinary function has the signature
`drive[S][R](step: S -> (S | R), seed: S) -> R`. A callback written as
`.(state: State) -> State | Done { advance(state) }` identifies the call's
result as `Done` without inspecting the callback body. An `impl(fills)`
macro receiving that call can use the result type. If the callback omits
its return annotation, the compiler can still infer `Done` from the declared
result of `advance(state)` while checking the inline `drive(...)` call.
The enclosing macro receives a value whose type is already determined.

This does not require every argument type to be fully determined in advance.
For instance, `match` can relate the results of directly supplied clauses
after their parameter types identify the alternatives they handle. An explicit
tuple exposes its components for that purpose; an ordinary function returning
a tuple supplies one computed value instead. Its signature alone does not say
whether it reorders, duplicates, or discards the arguments used to build it.
A computed tuple with a determined type remains a valid input; it just does
not expose its unfinished components. Ordinary match arms can still omit
their result annotations.

These rules keep compile-time expansion from depending on exploratory checks
of unfinished bodies. They do not excuse checking those bodies: an invalid
argument is still rejected even when the macro ignores its value. The
[macro guide](macros.md#marked-fills-implementations) explains the
precise input requirements and how library authors declare result relations.

## Type equality is not automatic conversion

Knowing that a value could be rearranged is different from having the required
type. `A & B` and `B & A` have different layouts; a nominal type remains distinct
from its payload type. Transparent type aliases name an existing type without
creating that distinction.

Kio makes structural rearrangement explicit with macros such as
`reorder_prod` and `widen_sum`, rather than trying conversions during every
type comparison. This keeps ordinary checking predictable and makes the
adaptation visible. Read [products](products.md), [sums](sums.md), and
[declarations](declarations.md) for the relevant constructions.

## Literal types and local inference

A scalar literal needs one concrete carrier. An explicit annotation such as
`42[Small]` selects it directly. Otherwise, a concrete expected return,
argument or binding type can determine it through ordinary local inference:

```kio
mod literal_choices;

host type Int role(i32);

host type Small role(i8);

host type Float role(f64);

host type String role(str);

host type Bool role(bool);

fn chosen_number() -> Int { 42 }

fn small_number() -> Small { 42[Small] }

fn greeting() -> String { "hello" }

fn fraction() -> Float { 42.0 }

fn enabled() -> Bool { .t }

fn disabled() -> Bool { .f[Bool] }
```

`role(...)` records which literal category a host type admits. It does not
make that type a candidate when the literal has no contextual type. Several
visible types may admit the same category without ambiguity in an already
concrete position. A transparent alias uses its normalized host type's role.

The four literal categories are integer, float, Boolean and string.
Write `.t` for true and `.f` for false. In `enabled`, the return type
determines the type of `.t`. In `disabled`, the annotation `[Bool]`
gives `.f` its type directly.

Integer roles include all signed and unsigned widths; `i32` and `i64` belong
to that same category. Float roles are `f32` and `f64`; Boolean and string
use `bool` and `str`. An integer token never becomes a float through context:
write `42.0` in a float position, not `42`. Floating syntax requires a decimal
point, including exponent forms such as `1.0e3`; `42e0`, `.5` and `1.` reject.

Inference remains local. A fully concrete binding pattern can check an
initializer, but an untyped `let` initializer must finish before the next
statement. `let value = 42; consume(value);` cannot use the later call to
choose a carrier. Write `let value = 42[Int];` or a concrete binding pattern.
A generic call may connect constraints from its arguments and expected result
within the existing finite call boundary. If those constraints never determine
the literal's carrier, annotate that literal; the compiler does not search
visible role-bearing types or choose a fallback.

Prefer ordinary inferred literals where the local context is clear. Add a
literal annotation when inference cannot determine a carrier, when an earlier
binding boundary needs it, or when the chosen width would otherwise be unclear.

After the exact carrier is determined, integer values must fit its signed or
unsigned range. Floats round once directly to the selected IEEE `f32` or `f64`
format; overflow is a type error, while subnormals and signed zero are preserved.
Failed admission or range checking never retries another type. See the
[literal value rules](../../specs/language.md#literals).

Follow annotation hints when a literal carrier is unresolved. For a missing
decimal point, editor fixes make an explicit spelling edit; they do not coerce
an integer into a float. A literal-alias repair authenticates the definition
and edits only the selected use, preserving its annotation and leaving the
shared definition unchanged. See the [literal diagnostic and edit rules](../../specs/cli.md#diagnostic-mapping).

The branching intrinsic separately checks one concrete Boolean specialization
before becoming an ordinary callable value. A generic result type is allowed;
a rigid generic Boolean type is not a role proof. The reference library's
`if` uses `types.Bool`. Import that type or rehost the `types` module
to use your own Boolean type. See
[builtin branching](builtin-modules.md#if-then-else).

## When Kio asks for more information

Start at the smallest boundary that lacks a type:

1. For a lambda, check its expected function type, the arguments supplied when
   it is called immediately, or its parameter annotations. Kio does not inspect
   parameter uses to guess missing parameter types.
2. For a generic call, check whether its arguments and result position select
   every type argument. Supply an explicit type argument when they do not.
3. For a local binding, put a complete annotation on that binding when its
   right-hand side needs context. There is no expression-level `e: T` syntax.
4. For disagreeing results, decide on a shared type and construct it explicitly.
5. For a named `fn`, check the declared result: omitting `-> T` means unit,
   not an inferred return type.

The [language specification](../../specs/language.md#type-system) gives the
precise rules. Surface inference finishes before the explicit
[Kio' core](debugging-with-kio-prime.md): local unknowns are not left for a host
backend to guess.
