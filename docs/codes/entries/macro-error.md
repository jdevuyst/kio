# macro-error

The compiler could not expand a macro or validate the code it returned.

If a compile-time operation needs more type information, supply a concrete
type argument or annotate the relevant input. If the macro returned a term
of the wrong type, compare its implementation with its declared result.
For a library macro, give the maintainer the call and the types in the
diagnostic.

When the macro itself rejects the call, see [macro-rejected](macro-rejected.md).
For examples of both failures, see [Testing macro errors](../../guides/macro-authoring.md#test-errors-at-the-right-boundary).
