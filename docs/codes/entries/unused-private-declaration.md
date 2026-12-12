# unused-private-declaration

A private declaration is unreachable.

The package’s public interface and its tests do not reach this private declaration. For example, after removing a public function that called a private helper, the helper can become unreachable as well. Check whether a caller was accidentally disconnected before deleting the unused code.
