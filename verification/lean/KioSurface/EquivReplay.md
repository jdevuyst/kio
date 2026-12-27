# Replaying an equivalence result

[The discharge loop](../../../kio-rs/src/cmd/test.rs) can print a stored
verdict without evaluating the terms again. The relevant observation is
the pass bit and the complete block of text, including the order and
contents of failing groups. A fault has a separate path and is never
stored as a verdict. Here is why an edit to a private function cannot
change this observation without changing the key.

## Find every possible body read

Fix the validated evaluator package. Give each ordinary definition a
number representing its canonical storage module and source name.
Take a site to be a path occurrence together with the value bindings
in scope there. [The scan](EquivReplay.lean) records ordinary definition
numbers for these sites. `found` supplies membership for any resolved site.
`retain` applies the [header theorem](../KioPrime/Header.lean) to provider
growth and accepted import additions, retaining existing identities.
An actual import edit also changes the package prelude.

Compare [collection](../../../kio-rs/src/cache/equiv.rs) with
[evaluator compilation](../../../kio-rs/src/normalization.rs) on the
substituted terms and function definitions.

- Root locals start with the claim's value parameters. An ordinary function
  starts again with its own parameters in its defining module. A lambda
  adds its value parameters. A let visits its right side before adding
  the binder for the body. Restoring only newly inserted names preserves
  outer shadowing. The evaluator finds the innermost slot. The collector
  needs only its existence. Type parameters do not hide value names.
- For a free bare reference, look first in the owner, then among selective
  imports by local spelling. The provider lookup uses the original name.
  A qualified reference uses the alias and the member even when a local
  has the alias's spelling. Both lookups use the checked import paths.
  Selective admission already implies visibility. Qualified lookup tests
  it at the use. The root tables from `eval_fn_tables` contain the same
  ordinary declarations. Newtype operations, host declarations, primitives
  and unresolved neutral atoms add no ordinary definition. Their lookup
  inputs are part of the shared frame.
- The remaining expression cases are literals, applications and sequences.
  A literal introduces no reference. Visit the callee, all value arguments
  and both sequence operands. Type arguments cannot contain an executable
  value reference. In particular the walk enters a lambda body even if
  discharge first returns a closure. Applying that closure while comparing
  two normal forms can still demand a private function in that body.

Thus every direct body read is in the initial set or among the edges
of a definition already entered. Passing, storing, applying or rendering
a closure can revisit its code and captured arguments. Neither introduces
a body from outside those sites. This argument concerns authenticated
evaluation of the package. It does not give the same authority to an
arbitrary embedding context supplied by a caller.

## From direct reads to the replay

`referenced_definition_closure` removes one pending identity at a time.
Represent a pending set with its next element first. The `Walk` relation
allows every ordering and duplicate elimination. Each new identity
enters `seen` once. Its lookup succeeds because the collector emitted
it only after finding that definition in the same immutable package.
There are finitely many definitions. Each first visit adds finitely
many pending edges. Repeated visits add none, so the walk terminates.
`finish` proves that the recorded identities contain every root and
are closed under the edges. Unvisited definitions have no such obligation.

A dependency can affect which body is demanded next. `Observe` permits
a continuation to depend on the body just obtained and to inspect any
previously available site or one exposed by that body. End at the actual
observation. This includes comparison and rendering after evaluation.
`replay` proves by induction on this read sequence that the same computation
on the second store obtains the same answer. Equality of the two recorded
maps suffices. Including more than the demanded bodies is harmless.

To apply this to the digest, assume collision resistance, intact storage
and deterministic execution. The framing separates compiler and render
settings, package declarations and imports, primitives and newtype inputs.
The per-claim part records the path, name, signature, substituted terms
and the sorted map of identities to definitions. The stable projection
erases diagnostic spans and phase metadata. Neither determines binder
selection, reduction nor the printed result of a completed claim. Errors
that need a source location run afresh. Equal keys therefore supply the
same fixed inputs and the map equality used by the proof. The command
restores source order independently of worker completion order. Each
claim allocates symbolic branch names from its own counter, shared by
all arms and comparisons in that claim. The counter starts at zero even
when an earlier claim ran on the same worker. Only the verdict and text
cross the cache boundary.

[The compiler comparison](../frontends/equiv.rs) changes a private function
behind a renamed import, a qualified reference and a returned closure.
It compares both fresh and cached output and status, checks the actual
hits, and retains a control where a parameter hides the imported name.
The Lean controls drop a later reference, discard a transitive edge
and substitute another recorded body.
