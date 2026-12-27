# Getting started with the Kio tooling

You'll create a package called `greeter`, change its greeting, and check
that it works. You'll also see how Kio reports a type error and how to
record the interface your host application uses.

[Install Kio](https://jdevuyst.github.io/kio/) first. Once you've created
the package directory, run the remaining commands there. The
[language tutorial](language.md) explains the syntax in more detail.

<!-- Accumulating harness: the tutorial builds one `main` module up
across Chapters 2 and 5. The host declarations live here; each {@loop}
member contributes the surface code the prose introduces. -->
<!--kio {harness=loop placeholder="__INSERT_CODE_HERE__" accumulate}
bridge {
  main;
}

mod main;

host type String role(str);
host fn print(p0: String);
host fn string_concat(p0: String, p1: String) -> String;

__INSERT_CODE_HERE__
-->

## Chapter 1 — Scaffold a package with `kio init`

Start in a new directory. `kio init` creates a package file with the build
settings and a module with a working example.

```sh
mkdir greeter
cd greeter
kio init
```

The directory supplies the default package name. Pass a name to override it, for example `kio init greeter`. Use lowercase words such as `greeting_card`. A word can end in digits, so `card2` works. A leading underscore is allowed in `_a`. Names such as `_`, `_1` and `_1a` are invalid.

In a new directory with Git available, the result looks like this.

```text
Package created  greeter
  Targets  js
  Added    greeter.pkg.kio
  Added    src/main.kio
  Added    README.md
  Added    .agents/skills/kio/SKILL.md
  Added    Git repository

See the js host guide with `kio manual cat docs/hosts/js.md`.
Run `kio setup` to see what’s installed, or `kio setup -i` to make changes.
```

The two Kio files are the package. The README introduces the package to new contributors. The skill points coding agents to Kio’s bundled guide. Git initialization only runs outside an existing repository. To create just the Kio files, use `kio init --no-git --no-skill --no-readme`.

For a guided start, use `kio init -i`. You can also choose targets directly. For example, `kio init --target js --target rust` configures both. Use `--no-targets` to defer that choice and keep the build cache. Add `--dry-run` to preview any of these commands.

If a package file or `src/main.kio` already exists, `init` stops before making changes. Use `kio setup` in an existing project. It shows which integrations are installed and what the defaults would add. Try `kio setup --defaults --dry-run` to preview them. The [agent guide instructions](../guides/manual.md#giving-a-coding-agent-the-kio-guide) explain how to add and remove the skill or the Kio section of `AGENTS.md`.

### Starting with a library

The greeting needs no external libraries. For a new package that uses
`if` or `match`, you can run `kio init --starter-deps` instead of plain
`kio init`. The wizard (`kio init -i`) offers the same choice. Kio fetches
the macro library with Git, which may need network access. You can also
[add it later](language.md#adding-the-macro-library).

### Choosing a license

You can leave the choice for later. Run `kio setup --license` to see
the list or `kio setup -i --license` to choose interactively. Both
`init` and `setup` also accept a license ID. For example, preview
an MIT license with a sample copyright holder.

```sh
kio setup --license=MIT --copyright-holder "Example Ltd" --dry-run
```

To create `LICENSE`, supply the actual holder and omit `--dry-run`.
Kio leaves existing licenses in place. Git downloads the catalog from
[Choose a License](https://github.com/github/choosealicense.com) on the
first request. Later requests can use the cached copy offline. Kio checks
for updates after 30 days. A preview uses temporary storage if it needs
a download.

### What the package file declares

`greeter.pkg.kio` is the package file. Its filename stem (`greeter`) is the package name.

```kio {variant=package}
pkg greeter;

build {
  cache "out/.kio-cache/";

  target js {
    out "out/js/";
    baseline es2020;
  };
}

bridge {
  main;
}
```

Two blocks do the work:

- `build { ... }` names a compilation target (`js`, writing under `out/js/`) and a cache directory. This is what `kio build` reads.
- `bridge { ... }` lists the modules whose public surface forms the package's **contract** with its host. Here it admits `main`, the one module we have.

`baseline es2020` pins the generated JavaScript compatibility contract. If the
field is omitted, `kio fmt` writes the newest concrete
baseline supported by that Kio version. `baseline latest` instead keeps following
the compiler's newest supported baseline, even after formatting. See
[Build blocks](../guides/pkg.md#build-blocks) for the build-file guide.

### The starting module

Open `src/main.kio`. The package's own modules live under `src/`.
The path inside that directory gives the module its name, here `main`.
This module asks the host for a string type and a print function, then
exports a `main` that prints a greeting.

```kio {variant=module}
mod main;

host type String role(str);

host fn print(p0: String);

pub fn main() { print("hello from Kio\n") }
```

The host supplies `String`. The declaration `role(str)` lets Kio use string
literals of that type. Here the parameter of `print` tells Kio which type
to use for the greeting.
See [literal types and local inference](../guides/typechecking.md#literal-types-and-local-inference).

A `host type` / `host fn` is a capability the **host** provides: the package declares the shape it needs and the host supplies the implementation when it loads the package. `pub` marks `main` as part of the package's exported surface. That is all the language you need to follow the rest of this tutorial.

## Chapter 2 — Write a little code

Let's greet someone by name. The host already supplies `print`. We also
need a way to join two strings, so add this declaration just below
`print` in `src/main.kio`.

<!--kio {harness=concat_declaration placeholder="__INSERT_CODE_HERE__"}
mod guide/concat;

host type String role(str);

__INSERT_CODE_HERE__
-->

```kio {@concat_declaration}
host fn string_concat(p0: String, p1: String) -> String;
```

Replace the existing `main` function with these two functions. Leave the
spacing in `greeting` as shown so you can see what the formatter changes.

```text
fn greeting(name: String) -> String {string_concat("hello, "[String],name)}

pub fn main() { print(greeting("Kio"[String])) }
```

When `main` calls `greeting("Kio"[String])`, the host joins `"hello, "`
and `"Kio"`. Then `print` receives the result.

## Chapter 3 — Format with `kio fmt`

Run the formatter to apply Kio's standard style in place.

```sh
kio fmt
```

The formatter lists the files it changed. You should see one name.

```text
src/main.kio
```

Open `src/main.kio` again. Notice the spaces inside the braces and after the comma.

```kio {@loop}
fn greeting(name: String) -> String { string_concat("hello, "[String], name) }

pub fn main() { print(greeting("Kio"[String])) }
```

Now check the formatting without changing any files.

```sh
kio fmt --check
```

This time the command should print nothing and exit with status `0`. In CI, a list of files and status `60` tell you which files need formatting.

At the package root, `kio fmt` selects the [package files and modules](../guides/pkg.md#where-modules-live).
For example, it leaves a sample program in `examples/` alone. You can
still format that file directly with `kio fmt examples/demo.kio`.

## Chapter 4 — Typecheck with `kio check`

Run `kio check` after an edit to catch syntax and type errors. It can update the compiler cache, but it works offline and leaves generated code alone.

```sh
kio check
```

Run this from the directory containing `greeter.pkg.kio`. Even
`kio check src/main.kio` checks the whole package.

In a directory without a package file, give `kio check` or `kio test`
every module filename, including imports. For example, `kio check hello.kio
helpers.kio` reads just those two modules.

A clean run is **silent and exits `0`**. If you have a type error, `kio check` prints it and exits with a code identifying the *category* of error (parse, type, name resolution, …) so scripts can branch on the kind of failure without scraping messages; the table is in [`specs/exit-codes.md`](../../specs/exit-codes.md).

Unused-code warnings normally let the check succeed. A private function used only in documentation still gets a warning, even if a checked example calls it. If another declaration links to the function, the warning points to that link so you can update the documentation before removing the function. Use `kio doc check` to validate the links and examples. Run `kio check --deny-warnings` in CI to require a warning-free package.

Try changing the call to `greeting(42)` and running `kio check` again.
Look for the part of the diagnostic that tells you what type the function
expects. Restore `greeting("Kio"[String])` and check again.

Carets mark the error in a source excerpt; secondary underlines show related
context such as the annotation requiring a `String`. Read that requirement
alongside the offending call before changing the source. For help deciding
where an annotation belongs, see [Understanding typechecking](../guides/typechecking.md).

An editor connected to `kio lsp` reports errors as you edit and offers quick
fixes for supported mistakes, including misspelled names and type/value
punctuation. Applying a fix rechecks the source. The editor shows the same warnings as `kio check` for
unused bindings, imports, private declarations and scoped-public declarations. Review the warning before
removing anything; prefix an intentionally unused name with `_`.

Try **Rename Symbol** on `greeting` in VS Code. Preview the change to see
how it affects both the definition and the call in `main`. Cancel the
rename to keep the names in sync with the rest of this tutorial.

The [editor setup guide](../guides/install-from-source.md#pointing-the-extension-at-your-binary)
explains how to connect VS Code to the compiler. The [recursion guide](../guides/recursion.md)
and [declarations guide](../guides/declarations.md#recursive-nominal-types)
explain recursive declarations. Exact diagnostic and code-action behavior
is in the [language-server reference](../../specs/cli.md#kio-lsp).

If a check takes longer than you expect, run `kio check --timings`.
Try it twice. On the second run, Kio may reuse the whole package.
Use `--timings=modules` to see what Kio rechecked after an edit.
If a macro accounts for much of the time, `--timings=macros` shows
the cost at each call site. Several calls can share one evaluation.

## Chapter 5 — Test with `kio test`

An `equiv` declaration claims that two or more expressions reduce to the
same value. `kio test` typechecks the whole package, then tests your own
modules' claims. Use `--include-deps` to test dependency claims too.

Add a claim to `src/main.kio` that pins down `greeting`'s behavior:

```kio {@loop}
equiv greeting_kio() {
  greeting("Kio"[String]);
  string_concat("hello, "[String], "Kio"[String]);
}
```

The claim says "calling `greeting` with `"Kio"` is the same as concatenating the prefix with `"Kio"` directly." Run the tests:

```sh
kio test
```

Each `equiv` prints a `pass` or `fail` line, and the run ends with a summary:

```text
  pass equiv `greeting_kio` in main

result: 1/1 equiv block passed
```

A package with no `equiv` blocks prints `no equiv blocks found` and exits `0` — having no tests is not a failure. A genuine equivalence failure exits `50`. For more on writing claims, see [Testing with `equiv`](../guides/equiv.md).

## Chapter 6 — Build with `kio build`

`kio build` reads the `build { ... }` block from the package file, hands each declared target to its backend, and writes output under that target's `out` directory. It typechecks first, so a package that fails `kio check` never reaches codegen.

```sh
kio build          # build every target in the build block
kio build js       # build only the target named "js"
```

If you commit generated files, run `kio build --check` to compare them
without rewriting them. You can narrow the check to a target with
`kio build --check js`. For documentation, `kio doc build --check`
compares every enabled site. Add `--format=html` to check just the HTML
site, or `--format=md` if you have enabled Markdown with `md_out`.
Both commands list missing, changed and extra files and return `41`
when files differ.

With no argument every target is emitted; giving target names builds only those (an unknown name is an error). Our package declares one `js` target, so both commands here do the same thing. The emitted JavaScript lands under `out/js/`. What the artifact looks like, and how to call into it, is backend-specific — see the host guide for your target: [JavaScript](../hosts/js.md), [TypeScript](../hosts/ts.md), [Python](../hosts/python.md), [Java](../hosts/java.md), [Rust](../hosts/rust.md), [Go](../hosts/go.md), [Swift](../hosts/swift.md), or [Haskell](../hosts/haskell.md).

<!-- markdownlint-disable-next-line MD033 -->
<a id="chapter-7--seal-the-contract-surface-with-kio-sig"></a>

## Chapter 7 — Seal the contract surface with `kio sig`

The package's **contract surface** is everything its `bridge` block exposes: the host capabilities it requires and the `pub` items it offers back. When that surface changes, consumers that loaded the package care. `kio sig` records each version of the surface in a changelog file (`greeter.sig.kio`) and gates changes on backward compatibility. The full contract is in [`specs/versioning.md`](../../specs/versioning.md); here we walk the everyday path.

Backends also use the sealed history in `greeter.sig.kio` when two entries would have the same name in the host language. The earlier entry keeps its name.

Start with `kio sig status`. Before the first version, the host interface
is empty. Our greeter needs the host to supply `String`, `print` and
`string_concat`. Adding requirements to the empty interface counts as
a breaking change, so the first status check exits with `80`.

### Stage, then commit

Review the listed host requirements. If they match the interface you
intend to publish, acknowledge them with `--force` and inspect the draft.

```sh
kio sig stage --force
kio sig status
```

The second status check returns `82`. The draft records the change and
still needs a seal. Commit it and check again.

```sh
kio sig commit -m "Initial greeter contract"
kio sig status
```

The first version is now sealed as `v(1)` and the status is `0`.
A package that only adds exports can use `kio sig stage` without
`--force`. If there are no changes, there is nothing to seal.

### Review the history

In that history, `add` introduces a declaration, `modify` changes one that is
still present, and `remove` drops one. Bringing back a removed declaration is
another `add`, not a `modify`, even though its earlier declaration stays in the
history.

`kio sig log` pretty-prints the changelog, each version with its commit message:

```sh
kio sig log
```

It takes read-only display filters: `kio sig log --breaking` shows only versions that carry a breaking change, and `kio sig log --since 1` scopes the output to versions after `v(1)`.

### The CI gate

`kio sig status` is the command CI runs to enforce the changelog. It compares the live surface against the last sealed version and exits:

```sh
kio sig status
```

- `0` — the changelog is up to date with the source;
- `81` — there is an unrecorded but **compatible** drift (run `kio sig stage`);
- `82` — a break is recorded but not yet sealed (run `kio sig commit`);
- `80` — the source **breaks** the sealed contract and the break is unrecorded (acknowledge with `kio sig stage --force`, or reconcile the source).

If you remove a sealed export without recording it, a whole-package check or build also warns you. Building the `kio-prime` target carries that history into the output directory. You can run `kio-prime sig status` there and get the same compatibility verdict. Use `check --deny-warnings` to make that warning fail the check.

Right after our `stage` / `commit`, `kio sig status` is clean and exits `0`. Add a new `pub fn` later and it reports `81`; `kio sig stage` then records it and clears the gate again. Bare `kio sig` prints the same status summary without changing anything, so it is the safe command to run when you just want to look.

## Chapter 8 — The loop, end to end

While editing, run `kio check` often. The other commands answer different
questions as you get ready to share your changes.

- **Is the code formatted?** Run `kio fmt` locally and `kio fmt --check` in CI.
- **Do the tests pass?** Run `kio test` to check your `equiv` declarations.
- **Can the host use the new code?** Run `kio build` and try the result in the host.
- **Has the public interface changed?** Check `kio sig status`. Review changes
  with `kio sig stage` and record them with `kio sig commit`.

## Chapter 9 — Where to go next

- [The Kio language](language.md) — a guided tour of the language itself: types, functions, sums, polymorphism, and structural glue.
- [`specs/cli.md`](../../specs/cli.md) — the exact command-line contract.
- [Trying ideas in the REPL](../guides/repl.md) — try definitions, inspect modules and look up source.
- [Host guides](../hosts/) — run a built package from JavaScript, TypeScript, Python, Java, Rust, Go, Swift, or Haskell.
