# example-1

This library defines the `scope` macro. Its two `equiv` laws check that
`scope { foo() }` and a block that first binds `foo` to a local name
both reduce to `foo()`. Neither law needs a host implementation of `foo`.

Copy this case to contribute a library. The empty `run.test-only` file
tells CI to compare the report from `kio test` with `expected.stdout`.
