# macro-rejected

A macro rejected the call. The named macro supplied the explanation, even if
it describes a type requirement.

Check the marked input against the macro’s requirements. For example, a
[`match` clause](../../guides/sums.md#matching-a-sum) must be a function.
If the message says a clause is unreachable, look for an earlier clause
that already handles the same cases.
If the whole call is marked, check all the inputs involved in the rule.

When the macro was imported under another name, the diagnostic also identifies
its original declaration. Use that name to find the library’s documentation.
If the inputs meet the documented requirements, check the implementation
or report the call to the library author.

This rejection has exit status `15`. For a compiler-detected expansion
failure with the same status, see [macro-error](macro-error.md).
