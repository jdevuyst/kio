# Writing Kio with an AI agent

Use this workflow when writing Kio in any project. Follow the project's own
conventions; the preferences here are defaults, not additional language rules.

## Finding the documentation

The installed compiler carries documentation matching its version. Read it
without a source checkout or network connection:

```sh
kio manual cat docs/README.md
kio manual tree
kio manual cat KIO-FOR-AGENTS.md
```

[The documentation catalog](docs/README.md) routes to the language and tooling
tutorials, topic guides, and host integration guides. Start there for ordinary
authoring. [The specifications](specs/) give authoritative rules for precise
questions; for example:

```sh
kio manual cat specs/language.md
```

Relative links in these files describe the bundled tree, not the consuming
project's current directory. Use `kio manual cat` with the resolved bundled path,
or export the tree for browsing and searching with local tools. Run
`kio manual export --help` for archive formats and extraction commands.

## Writing and checking

- For a new application that needs `if` or `match`, prefer `kio init --starter-deps`
  to fetch [the macro library](docs/guides/using-libraries.md#the-macro-library).
  In an existing package, check the dependencies first and
  [add the library](docs/guides/using-libraries.md#the-minimal-dependency-workflow)
  if needed. Import the macros you use, for example `import macros/match { macro match }`.
- Learn the package layout from [the package guide](docs/guides/pkg.md), and
  use [the tooling tutorial](docs/tutorials/tooling.md) for the development loop.
  Write the package's modules in `src/`. Run `kio check`, `kio fmt` and
  `kio test` from the directory containing the package file. Without a
  package file, pass every input filename to `check` or `test`.
  After changing a dependency's `rehost` or `retype` rules, run
  `kio dep remap` to apply them to the saved originals offline.
- When embedding a package, follow the [host guide](docs/README.md#host-integrations)
  for your language. Use the generated package as a dependency or compile
  the sources yourself. For the latter, check which files belong to the
  library before passing an entire directory to the compiler.
- If the project commits generated files, consider `kio build --check` and
  `kio doc build --check` with the project's targets and site formats.
  Status `41` means the generated files differ. Review extra files before
  removing them.
- Prefer surface syntax in ordinary programs. Use the tutorials and guides
  for tuples, nominal types, rows, branching, recursion, and imported macros;
  raw intrinsics belong in investigations of the explicit core.
- Default to qualified imports (`import path/to/module as p;`) and calls
  through the alias. To call an external macro by name, import it with a
  `macro name` selector. To use a macro operator, select its `op_macro` pattern.
  Use explicit selectors for other operators and names that belong in the
  module's local vocabulary. See
  [the language tutorial](docs/tutorials/language.md) and
  [UFCS spelling choices](docs/guides/ufcs.md#choosing-a-spelling).
- When calls nest deeply, consider a [chain](docs/guides/ufcs.md#choosing-a-spelling),
  a familiar operator or a named intermediate result. `input.>trim.>>render(template)`
  reads in data-flow order and means `render(template, trim(input))`. Keep the
  original grouping and evaluation order.
- Write one explicit type or binder per square-bracket group and one value group per
  function stage: `f[A](a)[B](b)`. Omit type groups when local context solves
  them. `f(a,b)` and `f((a,b))` pass the same product; one group never spills
  into a returned function. Use the same singleton brackets for type
  constructors (`List[A]`) and literal carriers (`42[I32]`, `count[I32]`);
  empty or comma-separated type brackets reject. See [call stages](docs/tutorials/language.md#calls-have-stages).
- Choose direct or receiver-style macro calls for readability. With
  [trailing blocks](docs/guides/ufcs.md#calls-with-trailing-blocks), a receiver
  enters the first prefix group forward or the last prefix group in reverse,
  before the projected blocks. The final prefix value and projected blocks
  form one product argument; earlier prefix groups remain separate stages. A
  reverse splice is written after the complete block chain. Keep label braces around a spliced nested child and
  around a reverse-spliced call's own final labelled child.
- Export deliberately: keep helpers private, adding `pub` when another module
  or a host-facing package surface needs the item.
- Prefer ordinary [inferred literals](docs/guides/typechecking.md#literal-types-and-local-inference)
  when a concrete local context determines their carrier. Annotate literals
  where the existing local boundary cannot determine a type, or where an
  earlier binding or numeric width needs to be explicit. A `role` admits a
  literal category; visible role-bearing types are never a candidate pool.
  Use a decimal point for floats, including exponent forms such as `2.0e3`.
- Prefer familiar operators for arithmetic, such as `subtotal + tax`.
  Reuse the project's operators or [define them](docs/guides/operators.md#define-and-use-an-operator)
  over existing functions, for example `op _ + _ { impl add_int }`.
- Read a library's complete [operator pattern](docs/guides/operators.md)
  before composing it: `_`, `__`, and `___` have different operand permissions,
  and a final symbol completes an atom. Use parentheses where chain claims
  compete. [Collection frames](docs/guides/variadic-operators.md) are bare or
  marked square pairs; element punctuation at a marked edge needs grouping.
- Use a Boolean for a predicate. When two alternatives represent domain cases
  that callers need to distinguish, give the cases names. For an optional
  value, follow the [sums guide](docs/guides/sums.md#optional-values).
- Reuse a library's public API when shared nominal identity matters. Use
  [the library adoption guide](docs/guides/using-libraries.md) for dependencies;
  do not clone a public abstraction merely to avoid understanding its API.
- When source behavior is surprising, inspect the explicit Kio' output using
  [the debugging guide](docs/guides/debugging-with-kio-prime.md). Keep ordinary
  source readable rather than copying lowered intrinsic trees back into it.

## Available language server features

For a one-off question about saved files, run
[`kio query`](specs/cli.md#kio-query). For example,
`kio query definition src/orders.kio 12:8` prints the declaration for the name
at line 12, column 8. Both numbers start at 1. Use `references` to find
callers, `hover` for types and documentation, `completion` for candidates,
and `signature-help` inside an argument. Add `--linger` to reuse analysis
across commands.

For a short saved file, [`kio view -P src/orders.kio`](specs/cli.md#kio-view)
prints numbered source with inline diagnostics and exits. Use `-P` to
avoid waiting for terminal input. For a large file, prefer a focused
query to printing the entire file.

Consider using Kio’s built-in [language server](specs/cli.md#kio-lsp) to
explore or refactor a package. Configure your LSP client to run `kio lsp`
for `.kio` files. The server sees unsaved edits sent by that client. Save
the changes you want `kio check` to verify.

- **Explore a file.** Use document symbols for an outline, folding ranges
  to collapse blocks, and semantic tokens to distinguish kinds of names.
  Document highlights show uses of the same binding in the current file.
- **Trace a name.** Use Go to Definition to resolve a name and Find References
  to locate its uses across the package. Prepare Rename checks the selected
  name before Rename proposes edits to the declaration and its uses.
- **Understand a call.** Hover shows types and documentation. Inlay hints
  reveal inferred types and type arguments. Use completion to find names in
  scope and signature help to identify the active parameter.
- **Fix a problem.** Check live diagnostics and request quick fixes. Some
  actions include their edits immediately. For example, **Use `()` for the
  unit value** replaces `{}` in expression position and preserves comments
  inside the braces. If an unfinished call reports both a malformed name
  and a missing `)`, a spelling fix changes just the name. Close the call
  separately. Resolve actions such as adding an import or creating a
  function to see the edits. A new function has placeholder types and a
  body to fill in. **Fix all Kio diagnostics** combines compatible fixes.
- **Refactor and format.** Request code actions for a selection even when
  there are no diagnostics. **Convert nested calls to UFCS** can rewrite a
  chain of calls. Review edits before applying them. Document formatting
  uses the same rules as `kio fmt`.

## Resolving uncertainty

Consult guides first and specifications for exact rules. If they contradict
each other, report the discrepancy with the relevant paths and compiler version;
the specifications define the contract. Also report ordinary language or idiom
guidance that is only discoverable in a specification or these instructions,
when the public guides should explain it.

Reproduce an alleged compiler limitation with a small example before inheriting
a workaround. Report genuine defects instead of presenting their workarounds
as Kio idioms. Distinguish a language requirement from a style preference, and
avoid changing unrelated project conventions while fixing an example.
