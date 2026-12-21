# Can Lean check the Rust implementation of Kio?

The [proof index](../PROOFS.md) distinguishes a theorem about a model from
a guarantee about the compiler that people run. A way to connect the two is
to translate the relevant Rust functions into Lean and prove that those
definitions implement the model.

**Neither Aeneas nor Anneal covered the compiler in this evaluation.**
Aeneas translated individual production functions well enough to check
theorems about them. It could not translate either typechecker. Anneal
could not capture the compiler. The results support keeping the current
Lean and Verus checks.

## What worked with Aeneas

[Charon](https://github.com/AeneasVerif/charon/tree/bea3fcc27f625ee05ffe2a1acd1d761e8d2f32b9)
reads Rust after type checking. [Aeneas](https://github.com/AeneasVerif/aeneas/tree/ab0f2177190919e93e9ad19ede397c239ab229eb)
translates that representation into Lean. The experiment regenerated
definitions for 30 selected functions and replayed handwritten proofs in
separate files. Examples included variance, byte classification, editor
snapshots and REPL refresh. A check of the Lean environment confirmed that
the selected names had definitions and occurred in theorem statements.
Removing a required statement failed that check.

One additional example shows both the value and the limits of the technique.
[The typechecker](../kio-rs/src/pass/typecheck_core/modules.rs) decides
whether it may run work in parallel. The theorem covered every execution
mode and every width that fits in a Rust `usize`. Sequential mode always
declines. Parallel mode accepts exactly the widths above one. Changing
`width > 1` to `width > 0` in the Rust code and regenerating the definitions
broke the proof. Width one distinguishes the two implementations.

This result says nothing about whether the work is safe to run in parallel.
Each theorem has its own assumptions. For instance, a graph traversal can
compute the right answer for the supplied edges even if the compiler missed
an edge when building the graph. External operations such as collection
access need their own contracts.

## Where the typecheckers stopped

Take the statement that when Kio accepts a program, the program has a typing
derivation under the language rules. To prove this about the implementation,
a proof needs the code that decides whether to accept the program. Translating
a caller while treating the checker as an assumed function leaves that step
open. A separate experiment on the evaluator demonstrated this failure mode.
The translation succeeded with the evaluator left opaque. Selecting its body
exposed unsupported control flow.

Charon captured the bodies of the [Kio checker](../kio-rs/src/pass/full.rs)
and the [Kio′ checker](../kio-rs/src/prime/typer.rs) separately. Aeneas
reported three groups of mutually recursive declarations in each capture.

1. In the [syntax tree](../kio-rs/src/ast.rs), a type depends on the stage of
   compilation. The stage determines the annotation, whose interface refers
   back to the type.
2. The [checking context](../kio-rs/src/pass/typecheck_core/env.rs) and the
   [traits for checking declarations](../kio-rs/src/pass/typecheck_core/declarations.rs)
   refer to one another.
3. Each implementation of the typing trait refers back to its own methods.

The translator rejects these mixtures of types, traits and functions.
A reduced example reproduced the first cycle. Giving it a concrete stage
allowed translation. Removing the annotation constraint from the production
trait caused nine compilation errors in five files. Even a successful
repair of this cycle would leave the other two. The failure occurs during
translation, before Lean can check a typing rule.

The same syntax representation also reaches lowering and code generation.
A combined capture of the eight emitters stopped at this shared dependency.
It does not establish that the remaining code in any one emitter would
translate. Even with translated emitters, a preservation proof needs a
relation between Kio values and the host’s values, calls and observations.

## Why Anneal did not resolve the gap

The evaluated [Anneal capture implementation](https://github.com/google/anneal/blob/694bbfacf0d2e21181de4801a125525951070bff/trusted/rustc-capture/src/lib.rs#L722-L728)
requires x86-64 Linux. On that target, an isolated arithmetic comparison
from the macro termination check reached a proof obligation. The arithmetic
step was proved separately in Lean. The complete Anneal run did not pass.
This leaves both the computation of the measure and its use by the compiler
outside that result.

Building on the supported platform and supplying compiled dependencies
would still leave the [type importer](https://github.com/google/anneal/blob/694bbfacf0d2e21181de4801a125525951070bff/trusted/rustc-capture/src/extract/types.rs#L798-L821)
and [capture restrictions](https://github.com/google/anneal/blob/694bbfacf0d2e21181de4801a125525951070bff/docs/alpha.md).
The experiment did not establish models for the shared ownership, maps and
external library operations used by the compiler.

## Reproducing the typechecker result

The December 2026 experiment used the default library features in
[`kio-rs`](../kio-rs/Cargo.toml), Rust nightly-2026-11-25, the Charon and
Aeneas revisions linked above and Lean 4.36.0 on ARM64 macOS. The two inner
checker functions are the relevant inputs. The SHA-256 digests below
identify their source files used in this comparison.

| File in `kio-rs/src/` | SHA-256 |
| --- | --- |
| `pass/full.rs` | `a863e9f854f9731baf975bb4164b4a0a50e1d23438e6af4417995fcf6520947f` |
| `prime/typer.rs` | `43a841423ea1d9f618e4fb2775a542161da1e13c6e5cf256985e27dbb150dff8` |

With the locked
dependencies available locally, run from `kio-rs/` in a disposable checkout.

```sh
out=$(mktemp -d)
capture_checker() {
  label=$1
  entry=$2
  shift 2
  charon cargo --preset aeneas --sysroot default --error-on-warnings \
    --rustc-arg=-Zno-codegen '--rustc-arg=-Zcrate-attr=recursion_limit="256"' \
    --opaque crate --start-from "$entry" --include "$entry" "$@" \
    --dest-file "$out/$label.llbc" -- --lib --locked --offline &&
  aeneas -backend lean -split-files -dest "$out/$label" "$out/$label.llbc"
}
capture_checker typing \
  crate::pass::full::typecheck_module_collect_elaborations_with_typecheck_scope
capture_checker prime_validation \
  crate::prime::typer::check_normalized_package_with_timing \
  --include crate::prime::typer::PrimeValidationTiming
```

For each input, check that Charon selected the function body before
interpreting the Aeneas diagnostic. Failure to resolve a name would invalidate
the comparison. The expected diagnostic identifies mixed mutually recursive
definitions. This reproduces the blocking result. The 31 individual
function experiments were separate from this check.

The key distinction for evaluating a later translator is whether it can
handle the actual Kio′ checker and its dependencies. A proof of a typing
rule that fails after a corresponding change to the Rust checker would
demonstrate a connection through this boundary. It would establish only
that rule. Full coverage would also require inference, macro evaluation,
elaboration, optimization and the semantics of each target.
