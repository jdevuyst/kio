# Kio documentation

Learn Kio here — tutorials to get started, topic guides for specific tasks, case studies of complete packages, and host guides for embedding Kio in a runtime. For the precise contracts, see [`specs/`](../specs/).

Use the [terminology reference](../TERMINOLOGY.md) to look up Kio-specific
terms and distinctions while following the learning path.

## Tutorials

New to Kio? Start here — these read top to bottom.

- [The Kio language](tutorials/language.md) — a guided tour: packages, modules, functions, types, tuples and nominal types, sums and pattern matching, polymorphism, macro calls, and structural glue.
- [Getting started with the tooling](tutorials/tooling.md) — one full lap of the dev loop on a tiny package: `kio init`, `fmt`, `check`, `test`, `build`, and sealing the contract surface with `kio sig`.

For exact command-line behavior, see [`specs/cli.md`](../specs/cli.md).

## Guides

Once you know the basics, choose the task below. Ordinary source starts with
the language guides; compiler pseudo-modules are a reference for macro
authors, not the starting point for products and sums.

### Writing the language

- [Understanding typechecking](guides/typechecking.md) — where types come from, how calls share information, where bindings stop inference, and when to add annotations.
- [Row-typed records with ordinary products](guides/products.md) — nominal fields, natural and target-ordered construction and updates, selection, and open product tails.
- [Structural sums and pattern matching](guides/sums.md) — `|`, named nominal alternatives, imported `widen_sum`, and exhaustive `match` clauses.
- [Aliases, nominal types, visibility, and purity](guides/declarations.md) — transparent aliases, nominal and existential types, explicit recursive-data scopes, scoped exports, and transitive purity.
- [Recursion](guides/recursion.md) — `rec` declarations, `recur` calls, and the `poly` / `cont` / `escape` annotations with their loop capabilities.
- [UFCS calls](guides/ufcs.md) — `.>`, `.>>`, `.<`, and `.<<` call splices.
- [Operators](guides/operators.md) — fixed `op` declarations and the slot vocabulary.
- [Variadic operators](guides/variadic-operators.md) — four fold modes, compound elements, finalizers, and collection literals.
- [Error handling](guides/error-handling.md) — `T | E` for recoverable errors and `!` for functions that never return.
- [Dependency injection](guides/dependency-injection.md) — capabilities as product values, nominal field bundles, and open product tails.
- [Higher-kinded types](guides/higher-kinded-types.md) — kinds, type-constructor application, nominal instance types, and imported `do` sequencing.

### Packages and libraries

- [Package files and bridges](guides/pkg.md) — host contracts, targets, dependencies, materialization, rehosting, and retyping.
- [Using libraries](guides/using-libraries.md) — the local/Git workflow, re-rooted imports, and the reusable repository libraries.
- [Dynamic loading](guides/dynamic-loading.md) — emitting, loading, contract-matching, instantiating, and calling a Kio' package at runtime.

### Testing, documentation, and debugging

- [Error and warning codes](codes/README.md) — look up a compiler or editor keyword, a warning you can silence, or a command’s exit status.
- [Testing with `equiv`](guides/equiv.md) — symbolic partial evaluation, residual normal forms, and `kio test`.
- [Writing Kiodoc](guides/kiodoc.md) — checked Markdown snippets, `///` comments, references, and item directives.
- [Trying ideas in the REPL](guides/repl.md) — try definitions, inspect modules and [query a saved file](guides/repl.md#ask-about-a-saved-file).
- [Debugging with Kio'](guides/debugging-with-kio-prime.md) — inspect the lowered core when surface behavior is surprising.

### Compiler-facing material

- [Defining macros](guides/macros.md) — the checked-term ABI, reflection, captures, diagnostics, and total compile-time recursion.
- [Building and testing macros](guides/macro-authoring.md) — a runnable authoring progression through generated bindings, captured templates, reflected walks, fills, blocks, and behavior tests.
- [Builtin modules](guides/builtin-modules.md) — generated exhaustive reference for `__intrinsics__` and `__comptime__`.
- [The open-world story](guides/open-world.md) — what open-world compilation means for imports, inference, and macro design.

### Tooling

- [Kio settings](guides/settings.md) — find your settings file and choose how long to keep analysis in memory.
- [Reading the bundled manual](guides/manual.md) — offline documentation, discovery, and archive extraction with `kio manual`.
- [Shell completions for `kio`](guides/shell-completions.md) — generate and install `bash`, `zsh`, or `fish` completion scripts.
- [Installing Kio from source](guides/install-from-source.md) — build the CLI and VS Code extension and configure format-on-save.

## Case studies

End-to-end read-throughs of the runnable proof-of-concept packages under [`test-data/poc/`](../test-data/poc/). Everything a page shows is real code from the package itself, never simplified for the page. The harness checks and runs these packages across supported targets under CI-selected coverage. Read one when you want the whole picture of how a body of Kio fits together, not just the slice a topic guide isolates.

- [The optics library](poc/optics.md) — [`test-data/poc/optics/`](../test-data/poc/optics/): lenses, prisms, and isos as function pairs, the spine palette and `match` in use, an operator DSL, and every `equiv` law.
- [Higher-kinded types](poc/hkt.md) — [`test-data/poc/hkt/`](../test-data/poc/hkt/): kinded brands, first-class instance dictionaries, `do` pipelines over an abstract type constructor, and a `derive` instance pick.
- [The macro library](poc/macros.md) — [`test-data/poc/macros/`](../test-data/poc/macros/): the source-to-target coercion palettes (algebraic and spine), `match`, `derive`, and the reflected-type vocabulary, documented per form with their `equiv` laws.
- [Dynamic loading](poc/dyn_load_prime.md) — [`test-data/poc/dyn_load_prime/`](../test-data/poc/dyn_load_prime/): a host loads a pre-compiled package from its emitted Kio' image at runtime, contract-matches it, and calls its exports through a universal existential surface.

## Host integrations

How to embed a Kio package in each supported host.

- [JavaScript](hosts/js.md) — building with the js backend and calling into the package from JS.
- [TypeScript](hosts/ts.md) — building with the ts backend (the JS `.js` plus a generated `.d.ts` typed skin) and calling into the package from TypeScript.
- [Python](hosts/python.md) — building with the python backend and calling into the package from Python.
- [Java](hosts/java.md) — building with the java backend and calling into the package from Java.
- [Rust](hosts/rust.md) — building with the rust backend and calling into the package from Rust.
- [Go](hosts/go.md) — building with the go backend and calling into the package from Go.
- [Swift](hosts/swift.md) — building with the swift backend and calling into the package from Swift.
- [Haskell](hosts/haskell.md) — building with the haskell backend and calling into the package from Haskell.

## Snippets

Kio code snippets in these files are written in **Kiodoc** — GitHub-flavored Markdown plus a small set of fence-attribute directives. `kio doc check` validates the snippets, `kio doc fmt --check` gates their canonical formatting in CI, and `kio doc build` renders this tree, together with each module's `///` doc-comments, into a per-module documentation site.
