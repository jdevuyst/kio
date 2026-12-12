# literal-type-needed

A literal needs a concrete type.

The literal is well formed, but the available type information does not determine which host type represents it. For example, an isolated `let` initializer containing `42` needs a concrete integer type. If the module has an integer carrier called `Int`, write `42[Int]`. You can also give the expression a concrete expected type.

In the editor, choose the intended carrier from the offered fixes when one is available. If the carrier is already known and the literal exceeds its range, change the literal or choose a type that can represent its value. See [Understanding typechecking](../../guides/typechecking.md).

This condition belongs to [type-error](type-error.md).
