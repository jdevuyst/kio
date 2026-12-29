# Defining macros

<!-- markdownlint-disable-next-line MD033 -->
<a id="defining-macros"></a>

A macro generates code while Kio checks a call. Its declaration tells
callers what arguments to supply and what result to expect.

The implementation is an ordinary pure Kio function. It can inspect types
through reflection and use the arguments to construct a checked term.
Kio substitutes that term for the call when translating the program to Kio'.

This guide introduces a small identity macro and explains the declaration
and reflection rules. Start with the [language tutorial](../tutorials/language.md)
for ordinary functions, generic types, sums, and imports. For a complete package
that generates and tests lets, lambdas, calls, type walks, fills, and blocks,
follow [Building and testing macros](macro-authoring.md).

## Calling a macro in stages

The macro's public type exposes the same stages as an ordinary callable.
For `[Source] Source -> [Target] Target`, `convert(value)[Target]` supplies
the source and then its target type. `convert(value)` can omit the target when
local context determines it. A receiver spelling is `(value.>convert)[Target]`;
brackets on the UFCS callee itself would instantiate a binder before the
receiver instead.

The compiler checks the whole written chain against the macro's declared
type before running its implementation. Later stages can supply type
information needed by earlier arguments; grouping the chain does not force an
early expansion. The generated code cannot make an otherwise invalid input
valid. If that code returns an ordinary function, later calls on it are normal
function calls, rather than extra inputs to the macro. A `let` ends the
connection, and the macro itself is never a first-class value.

<!-- markdownlint-disable-next-line MD033 -->
<a id="a-complete-checked-macro"></a>

## A complete checked macro

The implementation below receives the source type, checked source term, and
a required target type. The caller supplies that target explicitly or through
context. The implementation returns the source term, and the compiler checks
that it has the requested result type:

<!--kio {file}
pkg guide;

bridge {
  guide/**;
  library/**;
}
-->

<!--kio {file}
mod library;
-->

```kio {file}
mod library/identity;

import __comptime__;

pure fn checked_impl(
  , _ct: __Comptime__
  , _source: __Type__
  , value: __Checked_term__
  , _target: __Type__
  ) -> __Checked_term__ { value }

pub macro identity : [Source] Source -> [Target] Target { impl checked_impl }

pub macro identity_block : [Source] Source -> [Target] Target {
  block product;
  impl checked_impl
}
```

The consumer is a separate module, so it selects the macro explicitly:

<!--kio {harness=identity_consumer file placeholder="__INSERT_CODE_HERE__"}
mod guide/main;

import library/identity {macro identity; macro identity_block}

__INSERT_CODE_HERE__
-->

```kio {@identity_consumer}
pure fn keep_unit(value: .) { identity(value)[.] }
```

In the editor, hover over `identity` to see its declaration, documentation,
and the result type of this call. Signature help shows the macro’s public
type while you write its arguments. Go to Definition opens the macro declaration.

For a generic consumer, the same import and trailing target slot look like:

<!--kio {harness=generic_consumer file placeholder="__INSERT_CODE_HERE__"}
mod guide/generic;

__INSERT_CODE_HERE__

fn check_keep() { keep(()) }
-->

```kio {@generic_consumer}
import library/identity { macro identity }

fn keep[A](value: A) -> A { identity(value)[A] }
```

The `macro identity` selector identifies the declaration kind. The call uses
the selected local name. An alias such as `macro identity as keep` changes that
local name; an ordinary value binder can shadow it. A macro name is a direct
call head, rather than a first-class value or a qualified invocation.

## Accepting trailing blocks

The second declaration, `identity_block`, uses the same implementation but
accepts its value through a trailing block:

```kio {@identity_consumer}
pure fn keep_block(value: .) {
  identity_block { value };
}
```

`block product` collects the block's expressions into one ordinary value:
an empty block supplies unit, one entry supplies that entry unchanged, and
several entries supply a product. The implementation receives the checked
value, not a syntax tree. For example:

```kio {@identity_consumer}
pure fn keep_pair(left: ., right: .) -> . & . {
  identity_block { left; right };
}
```

Semicolons separate entries. A final semicolon does not discard the last
expression or change the result. Product blocks admit expressions rather than
local bindings. A product already stored in `clauses` remains one entry in
`match (value) { clauses }`; the product's components are not wrapped in another
product layer.

There are three ways for a declaration to expose a block:

- `block product` supplies the expression value or product described above.
- `block thunk` supplies an ordinary zero-argument function. Its local
  bindings and final expression form the function body; an empty block returns
  unit. The macro decides where that function is called.
- `block sequence` supplies an ordinary polymorphic sequencing function.
  It receives a supplied step function and uses it for each `let x <- action;`
  binding or non-final action. Pure `let` bindings remain local, and the block
  ends with an explicit final action.

Descriptors select how each block becomes a value. The first is unlabelled;
later descriptors have distinct labels, such as `block thunk else`. Other
declaration entries can appear between descriptors without changing their order.
A block call supplies every declared block. Its final prefix value, if present,
and the projected block values form one right-associated product for one
function stage. Earlier prefix groups remain separate stages.
For example, `if (condition) { yes() } else { no() }` supplies the same arguments
as `if(condition, .{ yes() }, .{ no() })`. Each `.{ … }` is a thunk, short for
`.() { … }`. Only the selected branch runs. Once all blocks are present,
ordinary macro residualization applies. There is no partial application within
a product domain.

A macro may omit its whole quoted input from the generated code or use it
several times. Each use evaluates the expression where it appears in that
code. A generated `let` can evaluate it once and reuse the saved value; a
compile-time variable holding the quotation does not do that by itself.
If the generated code evaluates a product input, its components evaluate in order.
Pass a component as a thunk when it must be independently skippable; the
generated code can choose whether to invoke it.

An operator can also target a macro. A dotted operand slot wraps the whole
parsed operand in a unit-domain thunk, independently of these block descriptors.
For example, the control library's `op_macro _ && .__ { impl and }` makes
`a && b` supply the same product as `and (a) { b }`. See
[delayed operator operands](operators.md#delay-an-operand) for imports,
grouping, and evaluation.

<!-- markdownlint-disable-next-line MD033 -->
<a id="calling-a-block-macro"></a>

### Calling a block macro

A block-call head uses its local macro name, optionally grouped:
`if (condition) { yes() } else { no() }` and `(if)(condition) { yes() } else { no() }`.
Continuation labels follow their declared blocks. These are imported library
names, rather than reserved control words. Renaming a macro does not change
its syntax. At statement start, `let value { body }` belongs to native binding
syntax; use `let (value) { body }` or an import alias for a macro named `let`.

Written ordinary values between the head and first block are prefix arguments
and always use an argument list: `match (value) { clauses }` and
`form (left, right) { body() }`. The latter supplies one product, exactly as
`form ((left, right)) { body() }` does. To apply two prefix function stages,
write `form (left)(right) { body() }`: `(left)` is the earlier stage and
`right` combines with the block. Direct `form () { body() }` includes Unit in
that product, whereas `form { body() }` has no prefix value.
Block calls infer all type arguments; their explicit prefixes contain only
values. Names, literals and operator expressions all follow the same rule.
UFCS can supply a receiver without a written prefix list, for example
`value.>match { clauses }`; the receiver creates a prefix value before the
blocks are projected. With several written prefix groups, forward UFCS inserts into the
first and reverse UFCS into the last. Neither inserts into a projected block.

The list also makes nested ownership clear. In
`outer (convert(value)) { body() }`, `convert(value)` is a blockless prefix
argument. To supply another complete block call as the prefix, write
`outer (inner (value) { first() }) { second() }`. Inside the prefix list,
operator expressions follow their ordinary grouping rules.

Only a final labelled block can omit its wrapper braces around one complete
nested unspliced block call. Thus `if (a) { first() } else if (b) { second() } else { last() }`
has the same ownership as a braced nested call. If another block belongs to
the outer call, keep the wrapper braces. The formatter performs this elision
only when it preserves the comments. A spliced child keeps its label braces:
`outer (a) { A } label { inner (b) { B }.<r }`. A reverse-spliced outer call
also requires its final label braces:
`outer (a) { A } label { inner (b) { B } }.<r`. Grouping the whole call does
not waive this requirement, and the formatter retains the braces. Direct and
forward calls keep the shorthand; ordinary deeper chains inside an explicit
block may still use it. See [trailing-block UFCS](ufcs.md#calls-with-trailing-blocks)
for all four directions and the brace-insertion diagnostic.

For a sequence binding, a complete pattern annotation such as
`let .(value: T) <- action;` can check the source payload against `T`. Without
a complete annotation, the source must determine its payload before later
uses of `value`; those later uses cannot rescue an ambiguous source. A partial
annotation on a tuple leaf does not supply an expected type for the whole
source. These are ordinary source-closing binding rules, not a search through
possible providers.

The parser and formatter use the written head, grouping and braces without
loading the macro's provider. Once the macro resolves, Kio checks its
descriptors and treats the blocks as the ordinary values described above.
Adding unrelated declarations cannot change the parse or the selected macro.

## Declaration ABI

The ordinary `impl` field contains a lexical path to a function whose type must
match the reflected ABI below. Use a bare local or selectively imported name
such as `checked_impl`, or select through an explicit module alias such as
`helpers.checked_impl`. The shared path grammar can also name a local/imported
nominal member directly or through an identity alias, but a constructor or
projector has its ordinary member type, which does not match this ABI; define
an ABI-shaped function instead. Calls, inline lambdas, and slash-qualified
package paths such as
`library/helpers.checked_impl` are rejected in the field.

You can group the whole implementation path or any capture name in parentheses,
including nested groups. Formatting removes the redundant groups. After `impl`,
`(fills)` selects the fills schedule only when another target follows:
`impl(fills) (checked_impl)` uses that schedule, while `impl (fills)` names an
ordinary function called `fills`.

The path follows ordinary expression source order: a same-module ordinary
function, host function, or recursive-group member must appear first. The same
is true of the nominal or identity-alias head used to qualify a constructor or
projector. Local captured types and functions, including host declarations,
must also appear before the macro. A same-module alias
or selective self-import does not make a later declaration available early.

Use ordinary `impl` when the implementation needs completed arguments.
Every declaration listed in `captures` must be at
least as visible as the macro because a quoted capture may survive in the
generated runtime term. An implementation declared in the macro's
defining module may remain private, and any implementation may call private
helpers in its own module. A target declared in another module must be
ordinarily importable into the defining module, but need not meet the
macro's outward visibility. Calling an external macro by name requires importing
its declaration. Its compile-time implementation details can stay private.

To target another module, import the function selectively or import its module
under an alias. That written `import` is the dependency; the compiler does not
search other modules for a matching function. Adding an unrelated declaration
therefore cannot change which implementation an existing macro uses.

Read the declaration as a sequence of call slots:

```text
macro identity : [Source] Source -> [Target] Target
```

For each macro call, the typer first applies the normal call rules: explicit
type arguments, `_` placeholders, value arguments, and an expected result type
all constrain those slots. The implementation's private parameter types do
not change call completion, grouping, partial application, or UFCS placement.
An exposed arrow or `forall` continues the public call type; parentheses
around a result type do not create a private implementation boundary.
It then calls the implementation with:

1. a leading `__Comptime__` proof;
2. any declared captures, in capture-list order;
3. one reflected argument for every call slot, in declaration order; and
4. an expected return value of `__Checked_term__`.

A function stage such as `Source -> ...` supplies one `__Checked_term__` for
its complete input. A product input is one quotation, and a unit input also
has a quotation: an expression returning `()` can still perform effects.
A stage that supplies only a type argument has no value quotation.
A type slot normally
becomes `__Type__`. A binder used only in the terminal result may instead use
`.` in the private implementation: it always receives unit, even when the
caller supplies an expected type. This natural mode lets the implementation
construct its result from the source. The compiler then checks that result
against any caller expectation. Required mode uses `__Type__` and refuses to
evaluate until that target is complete, even if the implementation ignores it.
There is no optional-presence branch.

Eligibility follows the exact lexical binder after alias expansion: it must
occur in the result and in no later value domain, with shadowing respected.
A dead binder is ineligible. In the example, `Source`, the source value, and
trailing `Target` become `_source`, `value`, and `_target`. Replacing only
`_target: __Type__` with `_target: .` makes this identity implementation natural
without changing its public call type. Other source-related type slots can
still receive information from ordinary public call constraints.

After evaluation, the typer checks the returned term against the declared
result. If result variables remain unsolved, the returned term's actual type
may solve them. This is target inference: it is local unification against the
declared result shape, not a search through declarations. A returned term with
the wrong type is rejected rather than inserted.

Suppose `id` has type `[X] X -> X` and `take` accepts a function of that type.
In natural mode, `identity` returns its checked input unchanged, so
`take(identity(id))` works for the same reason as
`let f = identity(id); take(f)`. The macro already knows the complete type
of its result. In required mode, write `take(identity(id)[_])` to ask Kio
to obtain that polymorphic type from `take`.

### Marked fills implementations

Use `impl(fills)` when an implementation must consume marked provisional
operands. Usually it relates an open declared result to value operands whose
structural headers are known before their bodies finish typechecking. The
reference `derive` implementation instead returns the context unchanged and
uses the marked reflected handles so specialization preserves an enclosing
generic binder's identity. Ordinary `impl` declarations are unchanged and do
not receive fill state.

A marked implementation receives:

1. the same leading `__Comptime__` proof;
2. a compiler-created `__Fill_ctx__` immediately after it;
3. captures and reflected declared slots in the same order as ordinary mode;
   and
4. an expected result of `__Checked_term__ & __Fill_ctx__`.

Marked result-only slots use the same natural `.` or required `__Type__`
choice. Other marked type slots remain `__Type__` handles. Each value slot is a checked recipe whose
product and lambda headers are available even when a nested body is waiting
for an expected type. The implementation runs once over those headers, returns
one checked result and the final context, and cannot enter or inspect a pending
body itself. It may return the original context unchanged when it has no
relation to append.

Before that implementation runs, every computed input needs a determined type,
even if the implementation will ignore the value. A known generic type such as
`Box[A]` is determined when `A` is a declared parameter; a factory call whose
type argument is still being inferred is not. The outside expected result and
already known sibling arguments may supply that information through the public
call type, but a later fill or callback body cannot supply it afterward.
Explicit tuples apply these rules to their components. For example, if `value`
has a known type and `identity` has type `[A] A -> A`, both calls in
`(identity(value), identity(value))` have determined types. A direct lambda is the
exception: all of its type binders and value parameters must be complete, and
no `_` placeholder may remain. Only unresolved goals in its final body result
may stay open.

An inner computed expression can finish ordinary typechecking before the outer
macro prepares its inputs. For example, a call whose callback body determines
its result can be used inline or bound to an ordinary `let` first. An inner macro
can likewise finish when its own inputs determine its result. This does not
supply a generic choice that needs information from the outer macro's action:
add a type argument or annotation, or change the composition, when the ordinary
arguments and context do not determine it. A computed input must be complete
before the outer implementation runs.

An ordinary call can also obtain its result type from a fully annotated
callback without checking the callback body first. For example, given
`drive[S][R](step: S -> (S | R), seed: S) -> R`, the callback signature in
`drive(.(state: State) -> State | Done { advance(state) }, seed)` determines
`R` as `Done`, just as passing a named function of that type does. This works
through enclosing ordinary calls too. The body is still checked before the
elaborated call is accepted, even if the implementation discards its value.
When a direct callback's parameter types are known, an independently typed body
supplies its whole result. For example, `.[A](x: A) { x }` has type `[A] A -> A`
whether you write it inline or assign it to a local first. In
`match (()) { .[A](x: A) { x } }`, the branch is generic and `match` selects
it at Unit. A written `-> A` expresses the same result explicitly.

A callback whose result still needs context can learn it through a compatible
sibling or an enclosing expected type connected to that result. A concrete
result annotation checks the body against the type you wrote. A later use of
an unannotated local cannot choose a type for its initializer. If a macro
inspects a type whose required shape is still unknown, the compiler reports
the failed observation at the macro call. A type argument or annotation at
that input can supply the missing information.

`__fill__(ct, fills, destination, candidate)` returns a new context with one
relation appended. Thread that returned context explicitly: the order of those
calls is the authored fill order. A destination must be the marked call's
declared result handle, not a reflected input or constructed tuple. Relations
for the same destination are adopted together as one finite common-result
group; append order preserves traversal but does not choose an inference
anchor. If the destination is already known, every candidate checks it. If it
is open, any candidate whose result is independently determined may establish
or refine it, and all other candidates must agree. A conflict or a group with
no determining candidate fails as a non-directional common-result problem. The
returned checked result can determine a natural result only after all its
producers finish and its own type is complete; it cannot supply context to an
unfinished producer. Unrelated declarations cannot change the group's result.

Use `__fill_result__(ct, fills, candidate)` to relate a candidate to the whole
terminal result without receiving or inspecting that result type. For example,
a natural branch-selection macro can append every clause's return type to one
context and build its dispatch term using a source-derived return-type handle.
All equations are adopted together, so choosing a handle for construction does
not privilege that clause during inference. The endpoint denotes the body
result, including its residual generic scope, rather than an enclosing residual
function. Both fill helpers preserve candidate dependencies and take effect
only through the returned context.

For example, a macro may return a fill relating `X[.]` and `Y[.]`, where
`X` and `Y` were opened from two generic callbacks. The compiler can check
the fill once it knows both callback types. A macro that directly asks
whether the parameters are equal needs that information when it asks.

`__term_specialize__(ct, term, pattern, target)` specializes a provisional
term's explicit leading type binders by exact structural matching, not
subtyping or containment, without changing fill state. Its three
arms are a specialized checked term, unit for a normal structural mismatch,
and diagnostic text for malformed or underdetermined specialization of
complete input. The pattern and target must be complete, and the term's
leading forall prefix and end head must be known. Observing missing information
raises an uncatchable compile-time error instead of either recoverable arm.

When a marked argument is an explicit tuple, its components' headers are
available separately. A call to the core product constructor `__pair__` works
the same way. An ordinary function call remains one value even if it returns
the same product type: the function may reorder, duplicate, or discard its
arguments, so its result does not expose the original argument headers. This
inspection does not evaluate a source argument twice.

## Reflected types and checked terms

`import __comptime__;` introduces the compiler-owned reflection vocabulary:

- `__Comptime__` is the immutable proof supplied first to every implementation.
- `__Fill_ctx__` is the opaque, call-local transcript supplied second only to
  `impl(fills)` implementations; source code cannot construct one.
- `__Type__` is an opaque handle to a resolved Kio type.
- `__Checked_term__` is a Kio' term paired with the type the compiler already
  checked for it.
- `__Type_name__`, `__Type_var__`, and `__Type_arity__` expose the bounded
  handles needed to inspect and rebuild types without turning compiler state
  into ordinary package data.
- `__Diagnostic_text__`, `Comptime_str`, and `Comptime_bool` are compile-time
  message, string, and predicate values.

Every callable helper takes `__Comptime__` first. Both `__fill__` and
`__fill_result__` take `__Fill_ctx__` second and return the descendant context.

Compile-time literals also take this proof: `__.t__(ct)` and `__.f__(ct)`
construct `Comptime_bool`, while `__"message"__(ct)` constructs compile-time
text. The surrounding parameter or return type determines whether that text
is `Comptime_str` or `__Diagnostic_text__`; the latter is used by diagnostic
helpers. These forms require `__comptime__` to be imported in the current
module. Ordinary `.t[Bool]` and `"message"[String]` construct host values
instead. Compiler-owned types have no host literal roles and cannot replace a
role-bearing host type through `rehost`.

Use `__comptime_if_then_else__(ct)(condition, yes, no)` to branch on a
compile-time Boolean. The last two arguments are Unit thunks; only the selected
body runs. The helper evaluates their expressions in order before choosing,
just as the runtime conditional does. Runtime `__if_then_else__`, `__and__`
and `__or__` instead require a host Boolean with `role(bool)`.

The proof keeps these values inside compile-time evaluation. Every compiler-owned
value type lowers to bottom for runtime code, so there is no runtime Boolean or
string representation hidden behind a compile-time type. To generate an ordinary
runtime literal, construct a checked term using the template API.

`__reflect_type__(ct)[T]` reflects a solved type argument. `__type_view__`
decomposes a type into the complete structural view: unit, bottom, product,
sum, function, forall, type variable, or named head. Equality helpers preserve
nominal and host identities; transparent aliases unfold. The function arm
contains its domain and result. The domain describes one complete argument
packet, including a product when the function accepts several components.
Corresponding parameters opened from equivalent complete generic types compare
equal, even when the types were built separately. Display names are not binder
identities. A comparison that needs unresolved type information fails instead
of returning a guessed answer; inspecting or storing an opened fragment need
not perform that comparison.

A checked term is stronger than an untyped syntax tree. Construction helpers
validate the type at every step, so a macro cannot return malformed Kio'
and rely on a backend to discover the problem.

## Constructing types and terms

Type constructors such as `__type_product__`, `__type_sum__`,
`__type_arrow__`, and `__type_forall__` build reflected types. Checked-term
constructors such as `__term_fn__`, `__term_call__`, `__term_let__`, and
`__intrinsic_pair__` build typed Kio' nodes.

When `__type_forall__` or `__term_type_fn__` introduces a parameter, its
returned Type or checked term cannot leave a parameter opened from another
generic type free. You can keep the other generic type intact, or instantiate
it with the new parameter before using its body. The new parameter, a live
enclosing constructor parameter, and a genuine free caller parameter may be
used normally. Passing an opened fragment through an ordinary generic helper
does not rebind it: the helper's type arguments are substituted normally.
Outside these construction results you can still inspect and store opened
fragments.

This helper builds the checked identity function at any reflected type:

<!--kio {harness=macro_helper placeholder="__INSERT_CODE_HERE__"}
bridge {
  kiodoc;
}

mod kiodoc;

import __comptime__;

__INSERT_CODE_HERE__

pure fn make_identity_impl(ct: __Comptime__, typ: __Type__, value: __Checked_term__) -> __Checked_term__ {
  let identity = identity_term(ct, typ);
  __term_call__(ct, __term_type__(ct, identity), identity, value)
}

macro make_identity : [A] A -> A { impl make_identity_impl }

pure fn exercise(value: .) { make_identity(value) }
-->

```kio {@macro_helper}
pure fn identity_term(ct: __Comptime__, typ: __Type__) -> __Checked_term__ {
  let fn_type = __type_arrow__(ct, typ, typ);
  __term_fn__(ct, fn_type, .(parameter: __Checked_term__) -> __Checked_term__ { parameter });
}
```

`__term_fn__` creates a hygienic parameter and passes its checked reference to
the callback. The callback receives the complete domain packet, and its
result must match the function result type. `__term_call__` applies
the same discipline to a callee and argument packet.

The checked example invokes this helper through a macro that constructs
an application of the generated function. The
[worked construction lesson](macro-authoring.md#construct-a-let-a-lambda-and-a-call)
shows the implementation, caller, and behavior test together.

Use `__term_type__(ct, term)` to inspect a checked argument's exact type.
Prefer the supplied folds over reflected products, sums, arguments, and kind arities to ad hoc encoding of compiler data.

Unknown information can be carried without being inspected. A known function
view can expose an unknown result child; constructing a product or appending a
fill can carry that child onward. Viewing the child itself, comparing it for
type equality, or displaying it requires information that is not available and
raises an uncatchable compile-time error. Rigid generic variables such as a
function's declared `A` are known and remain inspectable.

Root predicates need only the outer constructor. Spine folds need each
traversed right-spine head but may pass opaque elements to the callback.
`__type_args_fold__` needs a known head, and `__type_apply__` needs the head it
applies to; an unresolved required head fails rather than acting empty or
unchanged. Type instantiation and equality need complete operands. Viewing a named
type requires the outer constructor of each supplied argument to be known.
For example, the name of `Holder[Box]` tells you what kind of parameter
`Holder` declares. You get the same answer for any argument it accepts.
Discarding a result cannot hide a failure. An untaken branch does not fail.
These rules do not change the structural fuel requirements below.

## Three similarly named surfaces

These APIs live at different phases:

- `import __intrinsics__;` introduces runtime Kio values such as `__pair__`,
  `__left__`, `__right__`, `__either__`, and `__fst__`. A macro
  implementation may call them while computing, but they are still the core
  values ordinary Kio' terms execute.
- `import __comptime__;` introduces reflection and checked-term construction.
  These helpers run only during checking and do not become package runtime
  calls.
- Names such as `__intrinsic_pair__` and `__intrinsic_either__` are
  `__comptime__` checked-term constructors. They construct a checked term that
  calls the corresponding runtime intrinsic; they are not aliases for calling
  `__pair__` or `__either__` inside the implementation.

The one-to-one spelling is intentional: runtime `__pair__` corresponds to
checked-term constructor `__intrinsic_pair__`. Core term constructors and
intrinsic-call constructors remain separate so generated syntax cannot blur
the phase boundary.

## Captures

A macro does not gain arbitrary runtime values from its defining module.
List each declaration whose reflected type or checked runtime term the
implementation needs:

<!--kio {harness=captures placeholder="__INSERT_CODE_HERE__"}
mod guide/captures;

import __comptime__;

host type I32 role(i32);
pub pure fn id_i32(value: I32) -> I32 { value }

pure fn checked_impl(
  , ct: __Comptime__
  , i32_type: __Type__
  , id_i32_term: __Checked_term__
  , value: __Checked_term__
  ) -> __Checked_term__ {
  let fn_type = __type_arrow__(ct, i32_type, i32_type);
  __term_call__(ct, fn_type, id_i32_term, value)
}

__INSERT_CODE_HERE__

pure fn exercise(value: I32) -> I32 { checked(value) }
-->

```kio {@captures}
pub macro checked : I32 -> I32 { captures (I32, id_i32); impl checked_impl }
```

The capture list prepends implementation parameters in exactly that order. A
captured type contributes a quoted `__Type__`; a captured value contributes a
quoted `__Checked_term__`. Capturing does not execute the declaration during
elaboration, so host types and host functions may be captured for insertion
into generated runtime code. Here the implementation builds a call to the
captured `id_i32` and the checked example invokes `checked` on an `I32` value.
Its ABI is:

```text
pure fn checked_impl(
, ct: __Comptime__
, i32_type: __Type__
, id_i32_term: __Checked_term__
, value: __Checked_term__
) -> __Checked_term__
```

For a complete captured polymorphic function and an invoked type application,
see [the template lesson](macro-authoring.md#reuse-an-ordinary-polymorphic-function-as-a-template).

Captures are explicit dependency injection for generated code. Their visibility
must be at least that of the macro because generated code may retain them.
They also keep name resolution open-world: adding another declaration to a
module cannot change an existing elaboration because the implementation's input
set does not grow implicitly.

## Diagnostics

When you reject a call, explain which requirement the caller can satisfy.
Build the message as `__Diagnostic_text__` with `__"message"__(ct)` and the
display and concatenation helpers. The compiler names the macro and reports
[`macro-rejected`](../codes/entries/macro-rejected.md) (exit `15`), even
when your message describes a type requirement.

- Return `__macro_error__(ct, message)` for a problem with the call as a
  whole, such as a set of clauses missing an alternative.
- Return `__macro_error_at__(ct, input, message)` for a particular quoted
  input. You can select a component with `__intrinsic_fst__` or
  `__intrinsic_snd__`. If a call computes the product, the compiler marks
  that call. If you pass a generated local or a capture, it marks the
  macro invocation. Keep the original quotation for diagnostics when
  you use `__term_let__` to share a value at runtime.

Both helpers return a checked term. Include it in the result for the
rejection to take effect. For `impl(fills)`, pair it with the fill context.
See [Testing macro errors](macro-authoring.md#test-errors-at-the-right-boundary)
for the difference between a rejection and a compiler error in generated code.

## Purity

A `macro` declaration has no `pure` modifier. Its implementation always runs in
a pure compile-time context. The implementation must therefore resolve to a
`pure fn`, and every ordinary helper it reaches transitively must also be
marked `pure`.

That restriction applies to executable references in implementation bodies,
not to types or quoted runtime dependencies. Implementation ABI types and
local type annotations may mention any well-formed type, including host types;
named types in the macro's call type obey its visibility floor. Captures
remain subject to their declaration-visibility rule. A captured host function
is a checked term the implementation may put into generated runtime code; the
implementation does not call that function merely by capturing it.

Purity of the generated runtime term is a separate question. After macro
results replace their macro calls, the compiler validates the assembled Kio'
package again. A generated host-function or unmarked-function reference is
rejected when it lands in a `pure fn`, while the same term is allowed in an
ordinary function. A generated pure term is allowed in either.

## Total compile-time recursion

Use `__structural_recur__(...)` for recursive walks. It takes an initial fuel
value, an input, and a step function. The step receives the recursive callback
of type `(Fuel & Input) -> Result`, followed by the current fuel and input.
Every path through the step returns a value of type `Result`.

The evaluator measures the root fuel and checks every recursive callback:

- the next fuel must be strictly smaller than the current fuel and the
  initial fuel; passing the same-sized value is rejected even if it is a
  different object or contains a reflected handle;
- the helper's three operands and the callback's two operands may be written
  as flattened arguments or as one right-folded product packet;
- each fresh invocation starts its own descent from its initial fuel,
  including nested or higher-order calls;
- a saved recursive callback keeps its original bounds. Calling it on one
  branch does not reduce the fuel available to a sibling branch;
- unit, literals, finite constructor trees with measurable children,
  structurally determined reflection handles, checked terms, arities, and
  diagnostic text are measurable;
- a reflected type with a known outer structure can supply an initial size
  even if some parts remain open. The measure unfolds aliases and counts only
  established structure; reflection and fills still see the original scoped
  type. An unknown outer structure cannot supply fuel, and a projected value
  passed directly to the recursive callback must be complete;
- a reflected Type nested inside ordinary data counts as one item, including
  a completely opaque Type. Removing a data constructor can make progress even
  if its Type payload grows. Shrinking only a Type inside a fixed-size tuple
  does not make progress; pass that Type directly when traversing its structure;
- a determined child can remain measurable even when its parent is open;
- closures, opaque atoms, stuck terms, case splits, and recursive callbacks are
  not valid fuel.

Unmeasurable fuel or a non-descending callback is a totality failure (exit code
`16`). The diagnostic includes initial, current, and next measures when
available so you can find the failing edge. Ignoring the callback's result
does not erase the failure: compile-time evaluation reports its first failed
edge. The size check permits recursive macro code while ensuring that
every recursive path terminates.

To visit leading universal binders without inspecting a function's result,
use `__type_forall_prefix_fold__`. It threads an accumulator through the binders
in outermost-first order and returns the accumulator with the remaining Type.
A known Function can stop the fold even if its result is opaque. An unknown
next head fails rather than pretending the prefix has ended. The callback
receives the same binder handle as `__type_view__`; use `__type_var_arity__` when
its kind arity matters.

The [reflected product walk](macro-authoring.md#walk-an-actual-reflected-product-tree)
shows shrinking type fuel separately from generated-term state, with an invoked
transformation and a rejected non-descending edge. The generated
[Builtin modules](builtin-modules.md) reference contains the
complete helper scheme and a checked countdown example.

## From implementation to Kio'

Successful evaluation returns one checked term (and, in marked mode, the fill
context used to finish the call's typing). That term replaces the macro call.
The compiler then checks the resulting package as standalone Kio', including
the caller's `pure` promise. This second check ensures that generated code
obeys the same rules as handwritten core code.

Reflection, fills, and the macro action run only at compile time.
Compilation continues from ordinary, validated Kio' code, without a runtime
invocation of the macro. To inspect that result, follow
[Debugging with Kio'](debugging-with-kio-prime.md).

For an authoring and verification progression, use
[Building and testing macros](macro-authoring.md). For reusable implementations, read the checked
[`macros` library](using-libraries.md#the-macro-library) alongside this
guide. The exhaustive helper contracts remain in
[Builtin modules](builtin-modules.md).
