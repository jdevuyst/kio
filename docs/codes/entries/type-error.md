# type-error

Incompatible types.

Compare the type required at the marked expression with the type it produces. For a call, inspect the function’s input type and the type arguments at that call stage. For a literal missing its carrier type, see [literal-type-needed](literal-type-needed.md).

A macro call has a public type, too. Check that the arguments and the surrounding expression agree with it. If the macro itself rejected an input, see [macro-rejected](macro-rejected.md).
