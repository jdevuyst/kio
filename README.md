# Kio

<!-- markdownlint-disable-next-line MD033 -->
<div align="center">

[![Kio logo](website/branding/kio-logo-readme.png)](https://jdevuyst.github.io/kio/)

</div>

**Kio is an ultra-portable, embeddable programming language based on polymorphic lambda calculus with higher-kinded types.**

Website: **[jdevuyst.github.io/kio](https://jdevuyst.github.io/kio/)**

Current version: 0.3.7 (pre-1.0; expect breaking changes.)

## In a Nutshell

Kio transpiles to other languages, inheriting their reach — write a package once and run it in any of [eight host languages](docs/hosts/).

The language is designed to be:

- **Hosted** — Kio packages are components that run inside a host language/runtime, not standalone programs. The host supplies the package's capabilities (numerics, strings, I/O, …) and decides which exposed package entries to invoke.
- **Dynamically loadable** — alongside compile-time linking, hosts can load pre-compiled Kio programs at runtime. The interface stays statically typed, so type errors are caught at compile time.
- **Developer-friendly** — great diagnostics, fast feedback loops, and first-class tooling are part of the design contract, not afterthoughts.

## Hello World

```kio
mod hello;

host type String role(str);

host fn print(str: String);

pub fn main() { print("hello from Kio\n") }
```

The `host` declarations name the capabilities the package needs from its host — here a `String` type and a `print` function — while `main` is the entry the host chooses to call.

`role(str)` allows string literals of type `String`. Here, `print`’s parameter determines the literal’s type.

## Install

macOS, Linux, and Windows — install the `kio` command with one line:

```sh
curl -fsSL https://jdevuyst.github.io/kio/install.sh | sh
```

Windows (PowerShell):

```powershell
irm https://jdevuyst.github.io/kio/install.ps1 | iex
```

Prefer to build it yourself? `cargo install kio-lang --bin kio`. Prebuilt archives and checksums for every platform are on the [releases page](https://github.com/jdevuyst/kio/releases).

Get the Kio editor extension from the [Visual Studio Marketplace](https://marketplace.visualstudio.com/items?itemName=kio-lang.kio) or [Open VSX](https://open-vsx.org/extension/kio-lang/kio).

## Language Features

- **Macros** — type-driven metaprograms that generate typed code. For example, `reorder_prod((a, b))[B & A]` reorders a product to match the requested type. Familiar control forms such as `if (condition) { yes() } else { no() }` are library-defined too, rather than built-in control syntax.
- **Sound, decidable type system** — type inference and checking always terminate. As long as the host supplies values of the declared types, well-typed Kio code cannot fail with a type error at runtime.
- **Open-world compilation** — adding new declarations to a module body never breaks existing code that compiled before.
- **Predictable polymorphism with opt-in relief** — bidirectional elaboration over explicit binders (rank-N permitted), no implicit generalization, no backward type flow from later uses. Relief comes in two forms: inference fills uniquely-determined type-arg slots, and macros fill in the value-level glue where writing it by hand would be tedious.
- **Structural products, sums, and nominal types** — types compose directly with `&` and `|`. Nominal types give distinct identities to their payloads. These building blocks support recursive types, pattern matching, and row-typed records.
- **Higher-kinded types** — a function can take a type constructor such as `List` or `Box` as a parameter. Write `[*F]` to declare the parameter (`[*F]` is kind `*→*`) and `F[A]` to apply it to an element type. This lets libraries define `do (bind) { … }` once for different containers.
- **UFCS calls** — any function or macro can be called receiver-first: `r.>f(x)` is exactly `f(r, x)`, with four dot-splice variants (`.>`, `.>>`, `.<`, `.<<`) that place the receiver in different argument slots.
- **User-defined operators** — Kio has no built-in operators, so they are all yours to define. Fixed operators bind patterns of symbol tokens and operand slots to functions (`op`) or macros (`op_macro`), and can be prefix, infix, postfix, or n-ary — `+`, right-associating `::`, a ternary `? :`, and so on. `op_var` adds a bracketed, variadic form that folds elements through a step function, handy for lists, dicts, and other collections.
- **Strongly normalizing core** — every well-typed program in Kio', the desugared core, terminates (excluding host execution).
- **User-visible elaboration** — well-typed surface programs elaborate to Kio'. The REPL's `:normalize` prints an expression's residual normal form: simplified as far as possible, leaving values such as literals, unevaluated host calls, and intrinsic operations that cannot yet reduce.
- **Provable equivalence (`equiv`)** — an `equiv` block asserts that two or more expressions reduce to the same normal form under shared type and value binders; `kio test` discharges it by normalizing in Kio'. The check is decidable and exhaustive. It can establish a law or validate a refactor without running host code or sampling inputs.

## Tooling

- **`kio` CLI** — typecheck, build, test, format, generate docs, manage caches.
- **`kio sig`** — versioned contract-surface changelog: records a package's host/export interface, classifies a change as compatible or breaking before it ships, and gates CI.
- **Language server** — LSP implementation with hover, goto, references, completion, symbols, formatting, semantic tokens, rename.
- **Editor support** — tree-sitter grammar, VS Code extension, TextMate grammar.
- **REPL** — define functions, evaluate expressions and inspect modules. Features include automatic reloading, syntax highlighting, fuzzy completion, inline hints and multiline input.
- **Kiodoc** — doc generator with validated embedded Kio snippets.

## Documentation

- [Guides and tutorials](docs/) — learn and use Kio.
- [Terminology](TERMINOLOGY.md) — Kio-specific terms and distinctions.
- [Writing Kio with AI](KIO-FOR-AGENTS.md) — guidance for coding agents.
- [Reference libraries and examples](test-data/poc/) — reusable modules and worked examples.
- [Language specifications](specs/) — authoritative contracts.
- [Design rationale](DESIGN.md) — goals and design decisions.
- [Proof obligations](PROOFS.md) — type safety, termination, and other guarantees.

## Development Setup

The easiest way to get a working build environment is the dev container at [`.devcontainer/`](.devcontainer/), either locally with VS Code's "Reopen in Container" or in [GitHub Codespaces](https://github.com/features/codespaces). Local setup without the container is documented in [INSTALL.md](INSTALL.md).

## Contributing

Kio is maintainer-driven and built almost entirely with AI: the compiler, specs, docs, and tooling are AI-written, directed and reviewed by the maintainers, and aren't open to pull requests. The most useful contribution is a precise bug report — ideally a minimal `.kio` reproducer. One kind of pull request is welcome, though: an example program or library added under [`test-data/contrib/`](test-data/contrib/), which then joins CI and guards against regressions. Commits need DCO sign-off (`git commit -s`). See [`CONTRIBUTING.md`](CONTRIBUTING.md).

## License

Licensed under either of

- Apache License, Version 2.0 ([`LICENSE-APACHE`](LICENSE-APACHE) or <https://www.apache.org/licenses/LICENSE-2.0>)
- MIT license ([`LICENSE-MIT`](LICENSE-MIT) or <https://opensource.org/license/MIT>)

at your option.

### Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.
