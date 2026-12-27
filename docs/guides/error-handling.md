# Error handling

What can go wrong when you divide two integers? If the divisor is zero,
the caller needs a way to handle that case. In Kio you can put both
possibilities in the return type, `Int | Div_by_zero`.

The examples build one module. [Add the macro library](using-libraries.md#the-minimal-dependency-workflow)
and run `kio dep fetch` from the package root. Put these imports and host
declarations after the module header. Include your module and
[`macros/types` in the bridge](../tutorials/language.md#conditionals).

<!--kio {harness=error_imports placeholder="__INSERT_CODE_HERE__" accumulate}
bridge { kiodoc; }
mod kiodoc;
__INSERT_CODE_HERE__
-->

```kio {@error_imports}
import macros/control { macro if }
import macros/match { macro match }
import macros/spine_macros { macro fit; macro narrow_sum; macro widen_sum }
import macros/types { type Bool }

host type Int role(i32);

host type String role(str);

host fn is_zero(value: Int) -> Bool;

host fn divide(a: Int, b: Int) -> Int;

host fn int_to_string(p0: Int) -> String;

host fn print(p0: String);

host fn eprint(p0: String);

host fn exit(p0: Int) -> !;
```

## The bottom type `!`

The type `!` has no values. A function that returns `String | !` can
therefore return only a string. This is useful when a caller expects a sum
even for an operation that always succeeds.

`String` and `String | !` are distinct types. Use `widen_sum` to add the
unreachable arm and `narrow_sum` to remove it.

```kio {@error_imports}
fn never_fails(s: String) -> String | ! { s.>widen_sum }

fn unwrap_total(s: String | !) -> String { s.>narrow_sum }
```

The second conversion is safe because there is no value of type `!` for
`unwrap_total` to handle.

## Modeling real failure: `(T | E)`

Now give the error a name. Check the divisor before calling the host's
`divide` function.

```kio {@error_imports}
type Diverror = { Div_by_zero: . };

fn safe_div(a: Int, b: Int) -> Int | Div_by_zero {
  if (is_zero(b)) { widen_sum(Div_by_zero.mk(())) } else { widen_sum(divide(a, b)) };
}
```

The result type `(Int | Div_by_zero)` is "an `Int`, or a division error." The `if` arms both produce that same sum type; `widen_sum` uses the function's return type to pick the target.

## Consuming a fallible value

A caller dispatches with `match`:

```kio {@error_imports}
fn show_result(r: Int | Div_by_zero) {
  match (r) {
    .(n: Int) { print(int_to_string(n)) };
    .(_e: Div_by_zero) { print("division by zero\n") };
  };
}
```

Exhaustiveness is enforced — you cannot forget the error arm.

## Composing fallible steps

Suppose the next step can also fail with `Overflow`. The caller now has
two possible errors to handle. Use `widen_sum` to pass the division error
on without losing its identity.

```kio {@error_imports}
type Overflowtag = { Overflow: . };

// step error: Div_by_zero
// pipeline error: Div_by_zero | Overflow
fn widen_error(e: Div_by_zero) -> Div_by_zero | Overflow { (e.>widen_sum)[Div_by_zero | Overflow] }
```

Use `match` to decide whether to continue. On success, pass the integer
to the next step. On failure, return the wider error.

For an example of packaging that decision in a reusable `bind` function,
see the [higher-kinded types case study](../poc/hkt.md).

## Crashing on purpose

`(T | E)` is for failures the caller should *handle*. For failures that mean "this program is broken" — a violated invariant — a package can build a `panic` by sequencing the host's `eprint` and `exit`:

```kio {@error_imports}
fn panic[A](msg: String) -> A { eprint(msg); (exit(70).>fit)[A] }
```

`exit` never returns, so `panic` can stand in for a result of any type `A`. The macro `fit` converts the expression of type `!` to the type the caller expects.

## Where this leads

- [Structural sums + `match`](sums.md) — the sum machinery this guide builds on.
- [Using libraries](using-libraries.md) — the checked structural helpers used by the examples.
