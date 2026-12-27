# Context for destructuring `let` in full Kio

A complete pattern supplies an expected product to the initializer. A pattern
with one missing annotation leaves the entire initializer in synthesis mode.
Consequently, a lambda in that position needs its own parameter annotation even
when its corresponding pattern leaf is typed. The later use of the bound
function supplies no context to the earlier initializer. [Let bindings](../../../specs/formal/elaboration.md#6-let-bindings) · [Functions and lambdas](../../../specs/formal/elaboration.md#4-functions-and-lambdas)

The family binds two identity functions on distinct nominal types, `Left` and
`Right`. Each pattern leaf independently has a concrete annotation, an explicit
`_`, or no annotation. Each lambda parameter independently carries its concrete
nominal type or has no annotation. All written concrete types agree. The
initializer is admitted if both pattern leaves are concrete or both lambdas
can synthesize their type. `admit_iff` proves this decision against the two
admissible typing derivations in the fragment. `rows_complete` and `rows_unique`
prove enumeration of the 36 combinations, with 12 accepted cases. [Lean model](PatternLet.lean)

An independent decoder reads the exact files the compiler receives, including
the nominal types, both argument bodies and their uses. It checks each case's
four coordinates and checks the package manifest. The full compiler runs
`kio test --no-cache` on each package. Positive cases discharge exactly one
`equiv` assertion stating that applying the two bound functions preserves their
arguments in order. The standalone compiler also checks each positive case's
emitted textual Kio′. Each rejected case produces a type error. [Compiler comparison](../pattern.rs)

Three controls exercise different parts of the check. A mutated decision that
accepts a single concrete pattern leaf gives a wrong result that fails the
Lean theorem. Removing the written `_` from a rendered row changes the
coordinates the decoder recovers. Replacing the expected left result in an
`equiv` by a different variable of the same type still passes `kio check` and
fails the result assertion.

This family adds a boundary check to the existing suites. The explicit Kio′
application suite starts after surface lowering. The seeded generator exercises
broader types, syntax, diagnostics, and native execution, including generated
product parameter patterns and some destructuring lets. This suite varies how
checking context reaches the initializer of a product let. Its Lean theorem
ranges over the fixed two-leaf family. The compiler correspondence comes from
executing each rendered case. It does not cover mismatched concrete types,
recursive patterns, macros, arbitrary inference, or host execution. [Explicit type application](../../../evidence/prime-type-application.md) · [Kio generator](../../../ci/infra/kio-gen-rs/README.md)

Run `sh verification/lean/check.sh` with the pinned Lean and both compiler
executables. `--model-only` checks the theorem, emitted coverage and their
mutations without invoking either compiler.
