# Package files and bridges

Every Kio package has one package file at its root: `<pkg>.pkg.kio`.
A package — Kio's hosted compilation unit — is a named collection of local
Kio module trees plus that file. The package file declares build
configuration and a single `bridge { ... }` block that selects which of the
package's modules form its contract with the host.

A package is not a module. A module is a namespace and typechecking unit.
The capabilities a package needs from its host, and the entries it offers
back, are declared as ordinary items inside modules — not in the package file.
The package file only names, with module globs, which modules participate in
the host boundary.

The authoritative contract is [`specs/package.md`](../../specs/package.md);
this guide is the narrative companion.

## Starting a project

Run `kio init` in a new directory to create a JavaScript package. To pick
a different host, pass `--target rust` or use `kio init -i` for guided
setup. Kio installs its coding skill and initializes Git if available
outside a working tree. Use `--no-skill` or `--no-git` to skip either.

The new package also gets a `README.md` with common commands and links for
new contributors. Kio preserves an existing README, including one with a
different extension or capitalization. Use `--no-readme` to skip creation.

If you plan to use `if` or `match`, try `kio init --starter-deps`. Kio uses
Git to fetch the [macro library](using-libraries.md#the-macro-library)
for your compiler release. Commit `macros.dep.kio`, `macros.lock.kio` and
the `macros/` directory with your package. You still choose which macros
to import. The [conditional example](../tutorials/language.md#conditionals)
shows how to supply the Boolean type.

For an existing project, run `kio setup` to see what's installed. Use
`kio setup -i` to make changes. To preview a particular change, add
`--dry-run` to either command.

```sh
kio setup --defaults --dry-run
kio setup --git-hooks=fmt,git-artifacts
kio setup --remove --git-hooks=git-artifacts
```

The second command checks staged Kio formatting and verifies generated
files before each commit. The third leaves formatting enabled. Neither
command reformats files or stages edits. For a package with one ignored
generated file and no documentation, the hook might report

```text
  Check    fmt  2 staged Kio files
  Check    build  All configured targets
  out/js/  0 checked, 1 skipped by staged .gitignore
  Skip     doc build  No docs block
```

If your project commits generated files, the hook can catch a missing
directory as well as a stale file. It always checks tracked output, even
if a later ignore rule covers it. See the [complete list of checks](../../specs/cli.md#pre-commit-checks)
and the [setup options](../../specs/cli.md#kio-setup).

## The package file

A package file begins with `pkg <name>;`, where `<name>` matches
the filename stem. The optional `build` and `bridge` blocks can follow in
either order. `kio fmt` prints them in this canonical order:

1. `pkg <name>;`
2. optional `build { ... }`
3. optional `bridge { ... }`

There are no `env`, `export`, or per-root adaptation blocks: the host
boundary is computed from the modules the `bridge` block selects, not
enumerated in the package file.

```kio {file}
// logger.pkg.kio
pkg logger;

bridge {
  logger;
  logger/**
}
```

## Host declarations live in modules

A module declares what it needs from the host with `host type` and `host fn`
declarations, and what it offers with ordinary `pub` items:

```kio {file}
// logger.kio
mod logger;

host type String role(str);

host fn print(s: String);
```

Omitting a named function's return type means unit (`.`), for both `host fn`
and ordinary `fn` declarations. Write `host fn print(s: String);` for a host
capability that returns unit; write `-> Type` when it returns another type.

```kio {file}
// logger/main.kio
mod logger/main;

import logger {type String; fn print}

pub fn log_impl(s: String) { print(s) }
```

<!--kio {harness=logger_consumer file placeholder="__INSERT_CODE_HERE__"}
mod logger/check;

import logger {type String}
import logger/main {fn log_impl}

__INSERT_CODE_HERE__
-->

<!--kio {@logger_consumer}
fn check_log(s: String) { log_impl(s) }
-->

`host type` / `host fn` are signature-only declarations — no body. They are
always public and obey ordinary lexical scoping; another module reaches them
through a plain `import`, like any other item. A `host type` may carry a
`role(...)` annotation (`role(str)`, `role(i32)`, `role(bool)`, …) that records
which literal shapes the declared type accepts. Multiple host types in one
scope may carry the same role. A concrete expected type or explicit literal annotation determines a
literal's exact carrier; merely declaring or importing a role-bearing type
does not select it. The branching intrinsic checks a concrete Boolean
specialization, and the reference `if` shares its library's `types.Bool`.
See [literal inference](typechecking.md#literal-types-and-local-inference)
for the four categories, aliases and local inference boundaries.

A role-bearing host type is always zero-arity: type parameters and
`role(...)` cannot appear on the same declaration. Generic host types such as
collections remain roleless, and their parameters are ordinary types such as
`[T]`; a host type cannot bind a higher-kinded parameter such as `[*F]`.

Roleless host types and host functions can be generic. A host-owned collection
type, for example, is written as a parametric `host type`, and host functions
can bind the same type parameters:

```kio {variant=module}
// arrays.kio
mod arrays;

host type I32 role(i32);

host type String role(str);

host type Array[T];

host fn array_make_empty[T]() -> Array[T];

host fn array_push[T](a: Array[T], v: T);

host fn array_get[T](a: Array[T], i: I32) -> T;
```

A generic host type is still opaque: Kio knows `Array[String]` and
`Array[I32]` are applications of the host type family, but the array
representation and mutation semantics belong to the host functions. When a
generic host function has no value argument from which to infer a type
parameter, pass the type argument and its Unit value at the call site, such as
`array_make_empty[String](())`. When value arguments determine it, ordinary
inference is enough, as in `array_push(names, "ada")`. Any ordinary type
expression can fill the generic slot, including named aliases with nominal entries: a `type Item = { Sku: String; Count: I32; };` declaration can be
used as `Array[Item]` and `array_make_empty[Item](())`.

### Mutable host arrays and `rec(loop)`

Opaque host values are still ordinary Kio values. If a host function mutates
one, allocate it in Kio, pass the same value through a loop-driven walk, and
return it when the walk is done. For most program code, write the walk as a
`rec(loop)` function; see [Recursion](recursion.md) for the
recursion form. This module selects `I32` for the generic fill value's literal
and `Bool` for the branching operation; the host roles alone do not select them.

[Add the macro library](using-libraries.md#the-minimal-dependency-workflow)
and run `kio dep fetch` at the package root. Include both `array_fill`
and `macros/types` in the bridge so the host can supply the array
operations and the Boolean type used by `if`.

```kio {variant=module}
mod array_fill;

import macros/control { macro if }
import macros/types { type Bool }

host type I32 role(i32);

host type Array[T];

host fn leq_i32(p0: I32, p1: I32) -> Bool;

host fn add_i32(p0: I32, p1: I32) -> I32;

host fn array_make_filled[T](n: I32, fill: T) -> Array[T];

host fn array_set[T](a: Array[T], i: I32, v: T);

host fn loop[S][R](step: S -> (S | R), state: S) -> R;

rec(loop) fn fill_scores(i: I32, scores: Array[I32]) -> Array[I32] {
  if (leq_i32(i, 2)) {
    array_set(scores, i, add_i32(i, 10));
    recur fill_scores(add_i32(i, 1), scores);
  } else {
    scores;
  };
}

pub fn build_scores() -> Array[I32] {
  let scores = array_make_filled(3, 0[I32]);
  fill_scores(0, scores);
}
```

Host helpers are just ordinary function declarations, so text-processing
helpers live at the host boundary too. A package that wants to parse a simple
command language usually declares small inspection primitives and writes the
parser in Kio:

```kio {variant=module}
mod text_tools;

host type String role(str);

host type I32 role(i32);

host type Bool role(bool);

host fn string_eq(p0: String, p1: String) -> Bool;

host fn string_len(p0: String) -> I32;

host fn string_slice(p0: String, p1: I32, p2: I32) -> String;

host fn string_to_int(p0: String) -> I32 | .;

fn starts_with_add(line: String) -> Bool { string_eq(string_slice(line, 0, 4), "add ") }

fn add_payload(line: String) -> String { string_slice(line, 4, string_len(line)) }

fn add_amount(line: String) -> I32 | . { string_to_int(add_payload(line)) }
```

There is no ambient tokenizer or string standard library in Kio. Choose the
host functions your package needs, declare them in modules, expose those modules
through the package bridge, and keep the command grammar itself in ordinary Kio
code.

## The bridge block

The `bridge { ... }` block is a `;`-separated list of module paths, spelled the
same way an `import` statement spells them and extended with `*` and `**` shell-glob
wildcards. `*` matches a single path segment; `**` matches a whole subtree.

```kio {variant=package}
pkg app;

bridge {
  app;
  app/**;
  util/**;
}
```

The bridge selects whole modules. Read the declarations in each one to see
which side of the interface provides what.

- The host supplies each `host type` and `host fn`.
- The package exports its other public callables for the host to invoke.
- Public types describe the values those calls can exchange.

Adding a `host fn` or a `pub fn` to a matched module grows the corresponding
surface automatically; there is no item-by-item ledger to keep in step.

Entries keep their module namespace, so `a/main.main` and `b/main.main` are
distinct host entries even though both leaf names are `main`. There is no export
rename: an entry is named by its declaration under its module path.

## Modules and the contract surface

Regular modules do not import the package file — the package file selects them.
A module declares its own host needs and public items; the package decides which
modules' surface to expose by listing them in `bridge`. A module that no glob
matches is internal to the package and never reaches the host.

Three well-formedness rules keep the exposed contract self-contained:

- **Module completeness.** If a bridged module reaches a `host` item in another
  module, that other module must also be matched by some glob — otherwise the
  generated interface would hide a requirement the host has to satisfy.
- **Type closure.** Every named type reached through a host requirement or
  callable export signature must itself be exposed (its module matched and the
  type plain `pub`), recursively through transparent aliases and compound
  types. A public alias exposes its body. A public nominal type exposes only its
  nominal identity until a public constructor or projector exposes the payload
  in that member's signature. This keeps the interface self-contained without
  turning an opaque nominal type into its payload.
- **Duplicate export.** Two bridged exports may not collide on the same
  module-qualified path. Entries keep their module namespace, so such a
  collision would require duplicate same-leaf declarations in one module.
  Name resolution rejects those declarations before the bridge contract is
  checked, as an ordinary duplicate-name error rather than a bridge error.

A glob that matches no module is rejected as an almost-certain typo.

## Dependency files

A package can reuse another package through a package-root `<local>.dep.kio`
file. The filename stem and the `dep` header are the dependency's local
name inside the consumer. The `source` block names where the dependency comes
from, in **exactly one** of two forms — a local path or a remote git repository.

A **local path** dependency points at the dependency's package file with a
relative `/`-separated `path`:

```kio {variant=dependency}
// macros.dep.kio
dep macros;

source {
  path "../libs/macros/macros.pkg.kio";
}
```

A **git** dependency names a clone URL and a `ref` — a branch, a tag, or a
commit SHA. Add `path` when the repository contains several packages or the
package is nested:

```kio {variant=dependency}
// macros.dep.kio
dep macros;

source {
  git "https://example.com/libraries.git";
  ref "main";
  path "packages/macros/macros.pkg.kio";
}
```

Here `path` is relative to the Git checkout, not the consumer. It names an
existing package file inside that checkout, not a directory to search; symlinks
cannot select a manifest outside it. Use `/` separators and a relative path.
If the selected file is missing or invalid, fetching fails rather than choosing
another package. Without `path`, Kio requires exactly one package file at the
repository root or one directory below it. The standalone local-path form above
keeps its consumer-relative meaning.

Either way, the dependency's modules are re-rooted under the local name, so a
module that was `mod match;` in the dependency is imported as `macros/match` by
the consumer:

<!--kio {harness=imports_check placeholder="__INSERT_CODE_HERE__"}
bridge { kiodoc; }
mod kiodoc;
__INSERT_CODE_HERE__
-->

```kio {@imports_check}
import macros/match { macro match }
import macros/spine_macros as spine;
```

Importing from a dependency and exposing a package boundary are separate
steps. The consumer's `bridge { ... }` still controls the host contract, and
the same module-completeness and type-closure rules apply to re-rooted
dependency modules. If a bridged consumer module exposes a signature that
reaches a dependency module's types, or if the dependency module's host
declarations must be part of the consumer's host-facing surface, match the
re-rooted module in the consumer bridge just as you would for a local module:

```kio {variant=package}
pkg app;

bridge {
  app;
  app/**;
  macros/testapi;
}
```

The dependency file makes `macros/...` importable; the bridge entry makes the
needed `macros/testapi` host-facing declarations visible at the package
boundary.

### Pinning a git dependency

A git dependency is **fetched and pinned** so its `ref` resolves to one
reproducible commit. On the first resolve, the exact commit and a digest of the
dependency's contract surface at that commit are written to a `<local>.lock.kio`
file beside the `<local>.dep.kio`:

```kio {variant=lock}
// macros.lock.kio
lock macro;

resolved {
  git "https://example.com/libraries.git";
  ref "main";
  path "packages/macros/macros.pkg.kio";
  commit "0123456789abcdef0123456789abcdef01234567";
  sig "3f9c1e…";
}
```

The lock file is **committed to version control** — it is the pin. Once it is
present, resolution checks out the locked commit and never re-resolves the
`ref`, so a floating `ref` like `main` still produces a reproducible build. The
materialized module tree is committed alongside it; see
[§ The materialization model](#the-materialization-model) below.

The lock records the optional manifest path as well as the URL and ref. Adding,
removing, or changing that path makes the old lock stale; run `kio dep update`
to adopt the new declaration, or restore it. A pathless Git dependency has no
`path` in its lock. Two aliases can select different packages from the same
repository and commit: they share the checkout cache but retain separate locks
and materialized module trees.

Three subcommands manage these dependencies:

- **`kio dep fetch`** brings the dependency's checked-in modules up to date.
  For a Git dependency it records a commit on first use and honors that pin
  on subsequent fetches. Its status tells you when it used the cached commit.
  For example, if you delete a generated module, fetch can restore it while
  the upstream repository is offline. Use `kio dep fetch --dry-run` to see
  which module files would be written or removed and which locks would be
  created. Resolving a Git source can still contact its origin and populate
  the per-user cache during a preview.
- **`kio dep update`** re-pins git dependencies: it re-resolves each floating
  `ref` to the commit it designates *now*, rewrites the lock to that commit
  (and a fresh contract digest), and re-materializes the tree. This is the
  operation that advances a branch or tag to its current commit; a `path`
  dependency has no lock to move but is re-materialized from its current
  modules.
- **`kio clean dep`** removes the local copies of your dependencies.
  Preview the directories with `kio clean dep --dry-run`. Add a dependency
  name to select just that directory. These files are tracked, so save
  any edits first. The declarations, locks and shared downloads stay in
  place. Run `kio dep fetch` to regenerate the files or `git restore` to
  recover the committed copies.

`kio build`, `kio check`, and `kio test` consume the committed materialized
tree as ordinary source, so they need no fetch step on a fresh checkout.
`kio dep fetch` regenerates the tree (when a dependency source has changed, or
after `kio clean dep`); `kio dep update` is the deliberate step that moves a pin
forward.

### The update honesty gate

Re-pinning can adopt a contract-surface change in the dependency, so
`kio dep update` gates the move on whether that change is **compatible**. It
compares the dependency's contract surface at the old commit against the new
commit's, using the same compatibility relation `kio sig` uses, and:

- a **compatible** move rewrites the lock and succeeds;
- a **breaking** move against a dependency whose contract is **sealed** (it
  ships a committed `<pkg>.sig.kio` changelog) is an **error**, and the lock is
  left unchanged so you stay pinned to the reproducible old commit — pass
  `--allow-breaking` to downgrade the error to a warning and proceed anyway;
- a **breaking** move against an **unsealed** dependency is a **warning**, and
  the re-pin proceeds.

So an honest sealed dependency cannot silently feed you an incompatible surface
through a floating `ref`; you either get a compatible move or an explicit,
opt-in break. The lock's `sig` is what makes the gate work: it records the
contract surface that was pinned, so re-pinning compares the new commit's
surface against it rather than trusting the move blindly.

For the full contract, see
[`specs/package.md` § Dependency files](../../specs/package.md#dependency-files),
[`specs/cli.md` § `kio dep`](../../specs/cli.md#kio-dep-subcommand), and
[`specs/versioning.md` § Git-dependency contract gate](../../specs/versioning.md#git-dependency-contract-gate).

### The materialization model

Materializing a dependency re-roots its module tree under the local name and
writes those `<local>/…` modules to disk beneath the consumer's package root.
That tree is **committed to version control** — tracked in git, not gitignored —
right alongside the `<local>.dep.kio` and any `<local>.lock.kio`. A consumer
therefore checks in its dependency's whole **materialized closure**: when a
dependency declares its own dependencies, the consumer commits those nested,
already-materialized trees too, all nested under the one `<local>/` root.

Two things follow from committing the closure:

- **A fresh checkout is self-contained.** Every dependency module is already on
  disk, so `kio build`, `kio check`, and `kio test` find what they need without
  a fetch step. Cloning the consumer's repository is enough to build it.
- **Resolution never recurses.** Because the closure is already present,
  materializing a dependency is a single, non-recursive step — `kio dep fetch`
  reads the dependency's committed source and re-roots it; it does **not** walk
  into the dependency's own `*.dep.kio` and fetch *its* dependencies. Recursive
  fetch is disallowed by design. A dependency author publishes a package whose
  closure is already committed; a consumer materializes from that committed
  source.

The committed tree is **canonical**: it is byte-for-byte what `kio dep fetch`
regenerates for the chosen local root and adaptations, because materialization
pretty-prints each re-rooted module. Different aliases, rehosts, or retypes can
produce different bytes for consumers of the same shared dependency.

After fetching, review and commit the materialized module tree alongside its
dependency declaration and Git lockfile. Do not hide the tree with
`.gitignore` or edit its generated modules by hand: express adaptations in the
dependency declaration and fetch again. Ordinary builds and checks use the
source already on disk; they do not fetch or verify it against the remote.

Keep the original source separate from the copy Kio maintains. For example,
if `dep foo` reads `vendor/foo/library.pkg.kio`, Kio can clean `foo/` and
fetch it again from `vendor/foo/`. Reading `foo/library.pkg.kio` instead would
put the original inside the directory being cleaned. Kio reports the conflicting
paths before removing the source. Using only capitalization to distinguish
these directories can produce a portability warning.

To check whether your committed sources still match the dependency, run
`kio dep fetch --dry-run` from the consumer package root. To exercise a fresh
restoration in CI, start in a disposable checkout, run `kio clean dep` and
`kio dep fetch`, and compare the resulting dependency trees with the
committed files. The lock keeps both steps on the same Git commit.

### Reconciling a dependency diamond with `retype`

Cross-package nominal types are **identity-exact**: a nominal type is identified by
its `(module, name)` pair, so the *same-named* nominal type reached through two
different dependency paths is two **distinct** types. This is the property that
makes a Kio package boundary honest — a type named `Tag` in one package is never
silently the same as a `Tag` in another (the same module-qualified identity
governs all four type surfaces a signature can reach). But it has a sharp
consequence for **diamond dependencies**.

Suppose a consumer `app` depends on two packages, `core` and `widget`, and each
of them vendors its own copy of a shared `store` module that declares
`type { Tag: I32; }`. Re-rooted under the consumer, those become `core/store.Tag`
and `widget/store.Tag` — distinct nominal copies. A value minted as one cannot
flow where the other is expected:

<!--kio {file}
mod core;
-->

<!--kio {file}
mod widget;
-->

<!--kio {file}
mod core/store;

host type I32 role(i32);
pub type { Tag: I32; }
pub fn make_tag(value: I32) -> Tag { Tag.mk(value) }
pub fn tag_val(value: Tag) -> I32 { Tag.get(value) }
-->

<!--kio {file}
mod widget/store;

import core/store {type I32}

pub type { Tag: I32; }
pub fn make_tag(value: I32) -> Tag { Tag.mk(value) }
pub fn tag_val(value: Tag) -> I32 { Tag.get(value) }
-->

<!--kio {file}
mod widget/relay;

import core/store {type I32}
import widget/store {type Tag; fn make_tag}

pub fn relay_tag(value: I32) -> Tag { make_tag(value) }
-->

<!--kio {harness=nominal_copies file placeholder="__INSERT_CODE_HERE__"}
mod logger/nominal;

__INSERT_CODE_HERE__
-->

```kio {@nominal_copies check_exit_code=14}
import core/store { fn make_tag; fn tag_val }
import widget/relay { fn relay_tag }

// relay_tag returns widget/store.Tag

// tag_val wants core/store.Tag, relay_tag gives widget/store.Tag — a type error
fn mismatch() { let n = tag_val(relay_tag(7)); () }
```

The fix is a `retype` clause in the dependency file, which reconciles the
duplicate copies into one:

```kio {variant=dependency}
// widget.dep.kio
dep widget;

source {
  path "../widget/widget.pkg.kio";
}

retype widget/store to core/store;
```

`retype <local>/<mod> to <to>/<mod>;` names a re-rooted dependency module and a
counterpart module — another dependency's module, or one of the consumer's own —
that declares the same-named nominal types. During materialization, every nominal type
the named module declares is rebound to the counterpart. Public and scoped
heads become ordinary type aliases at their original declaration positions,
using a qualified provider import; private heads use a selective import instead.
Each spelling is introduced once, and the dependency's constructors, projectors, and payload
references all bind to the one shared nominal type instead of the dependency's
own copy. A trailing `.<Name>` on **both** sides restricts the remap to one
nominal type (`retype widget/store.Tag to core/store.Tag;`); omitting it remaps
every nominal type under the module. Each exact source nominal type may be selected by
only one statement: duplicate statements and module/per-type overlaps are
rejected before dependency output is written, even if they name the same
target. Separate per-type statements for distinct names are valid. The
counterpart must declare a same-named
nominal type with the same universal and existential parameter counts, the same
effective kind at each corresponding binder, and a structurally congruent
payload. A missing or incongruent counterpart is a dependency error reported
at materialization time, not a downstream typecheck failure.

Retyping applies to nominal entries introduced individually or in compact
groups. A selected entry may correspond to a same-named nominal entry at the
target, subject to the same kind, payload, visibility and member checks. The
materialized source uses ordinary aliases or imports to retain the selected
nominal identity; unselected entries keep their own identities.

The target must also be visible wherever the source type was visible, and
importable from each dependency module whose import is rewritten. Scoped
`pub(path)` restrictions use ordinary module ancestry; importing a name
privately into a target module does not re-export it. An invisible target is
rejected before replacing or pruning the affected dependency's materialized
modules, so an existing usable tree remains intact. This visibility check
also applies to previews and to dependencies whose files already match.
Ordinary fetch can have written other dependencies or locks before a later failure.

Public and scoped constructors and projectors must also keep their names and
remain accessible to the same modules. A member is only as visible as its
enclosing type: a public constructor in a private type is private, and one in
a scoped type is scoped. Fetch rejects incompatible public or scoped members
before changing the affected dependency tree. Private member visibility differences do
not prevent fetch; `kio check` or `kio build` reports an error if the dependency
still uses a member that the target no longer provides or makes accessible.

The worked end-to-end is the
[`exec_dependency_retype_diamond`](../../test-data/goldens/00_success/exec_dependency_retype_diamond/)
golden: `app` depends on `core` (which declares `Tag`) and `widget` (which
declares its own `Tag` and relays a value through it). Without the `retype`
clause, threading `widget`'s `relay_tag` result into `core`'s `tag_val` is a
type error and the build fails. With `retype widget/store to core/store;` in
`widget.dep.kio`, the two copies collapse onto one, the package builds, and the
shared `Tag` flows end to end.

<!-- markdownlint-disable-next-line MD033 -->
<a id="rehosting-a-dependencys-host-items-with-rehost"></a>

### Rehosting a dependency's host items with `rehost`

A dependency module can declare `host` items — types and functions its *own*
host was expected to supply. Re-rooted under the consumer, those move to
`<local>/<mod>`. The consumer can supply those requirements directly, or reuse
capabilities it already exposes through another module. A `rehost` clause
chooses the latter: it rebinds the dependency's host items onto a consumer
module that supplies replacements, sharing the consumer's type identities:

```kio {variant=dependency}
// foobar.dep.kio
dep foobar;

source {
  path "../foobar/foobar.pkg.kio";
}

rehost foobar/io to testapi/io;
```

`rehost <local>/<mod> to <consumer>/<mod>;` names a re-rooted dependency module
and a consumer module that provides replacements. During materialization, the
dependency module's host items are rewritten **in place** to forward to the
consumer: a host *type* becomes a `pub type` alias for the consumer's type, and
a host *function* becomes a forwarding wrapper that calls the consumer's
function. The rebound items keep their names and stay exported, so any module
that imported them keeps its import unchanged — the rewrite is local to the one
dependency module and touches no other. The consumer module must export an item
of a compatible type for each rebound name. If a host type declares a literal
role, its replacement must resolve to a host type with the same role; transparent
aliases are allowed. `kio dep fetch` checks these roles before publishing the
rewritten dependency. The rebound aliases and functions also undergo ordinary
typechecking. A dependency file may carry any number of `rehost` clauses, one per
dependency module to rebind.
Repeating a source module is a dependency error even if the target is unchanged.
Fetch rejects the repeated selector before writing that dependency's module
tree. Selectors for different source modules may share a target.

## Scoped visibility with `pub(path)`

A `pub` declaration is visible to the whole package and, when its module is
bridged, to the host. A `pub` may instead carry a **scope restriction**, written
`pub(<module-path>)`, to export only within a named subtree:

<!--kio {file}
mod app;

host type I32 role(i32);
-->

```kio {file}
mod app/internal;

import app {type I32}

pub(app) type { Token: I32; }
```

<!--kio {file}
mod app/check;

import app {type I32}
import app/internal {type Token}

pub fn roundtrip(value: I32) -> I32 { Token.get(Token.mk(value)) }
-->

<!--kio {harness=scoped_consumer file placeholder="__INSERT_CODE_HERE__"}
mod logger/scoped_check;

import app {type I32}
import app/check {fn roundtrip}

__INSERT_CODE_HERE__
-->

<!--kio {@scoped_consumer}
fn check_roundtrip(value: I32) -> I32 { roundtrip(value) }
-->

`pub(app)` makes `Token` importable from `app` and anything beneath it, and
sealed everywhere else in the package. The path must be a **prefix of the
declaring module's own path**: visibility relaxes only up toward an ancestor,
never sideways to an unrelated module or down to a narrower one, so a definition
is never visible where its own module cannot reach. A non-prefix path is a
compile error.

A scoped definition is strictly narrower than `pub`, so adding one can never
widen an existing import — open-world compilation holds. It also shapes the host
interface: because the host sits outside every module path, a `pub(path)`
definition is **not** exported to the host even when its module is bridged. Use
it for package-internal surface you want to share across a subtree of modules
without offering it to consumers or the host. The scope is admissible wherever
`pub` is a genuine choice, including a nominal type's `mk` / `get`
members; only `host` declarations cannot be scoped, since they are always
public.

## Sharing a nominal field across declarations

A nominal type can be used in multiple products without creating another
identity. Write the existing type as an operand in the later declaration:

```kio {variant=module}
mod shared_fields;

host type String role(str);

host type I32 role(i32);

type Item = { Sku: String; Count: I32 };

type Order = Sku & { Total: I32 };
```

Both aliases contain the same `Sku` type. See
[Structural products](products.md) and [Structural sums](sums.md) for
construction and use.

## Build blocks

The package file's optional `build { ... }` block sits directly after the
package header:

```kio {variant=package}
pkg app;

build {
  cache "out/.kio-cache/";

  target js {
    out "out/js/";
    baseline es2020;
  };

  target rust {
    out "out/rust/";
    baseline v1_100;
  };
}

bridge {
  app;
  app/**;
}
```

For the full key list, see
[`specs/package.md` § Build target files](../../specs/package.md#build-target-files).

Run `kio cache` to see where space goes. Use `kio cache info pkg` to find
the largest compiler caches and `kio cache path pkg` for their root.
To reclaim space, try `kio cache gc pkg` or clear just the generated
output cache with `kio cache clear pkg/artifacts`.

Shared Git downloads have their own name, `dep`. For example,
`kio cache gc pkg dep --max-size 1GiB --dry-run` previews a single
budget across both stores. Removing downloads may affect offline work
in other projects. See the [cache commands](../../specs/cli.md#kio-cache-subcommand).

`kio fmt` preserves written settings without adding omitted optional fields
or blocks, except for a host target's generation `baseline`. For example,
`baseline es2020` fixes the JavaScript compatibility contract; `baseline latest`
follows the newest baseline known to the compiler. If you omit the field,
`kio fmt` writes the current concrete baseline. Neither `baseline` nor
`output` accepts `()`. The [baseline table](../../specs/package.md#per-target-keys)
lists each backend's choices.

Values can use grouping parentheses: `out (("out/js/"))` is the same path
as `out "out/js/"`. The formatter removes the extra parentheses. These
settings still require their documented value kinds; grouping does not make
them expressions that call functions or compute a path.

To build the same package more than once for one backend, give each target a
name. The pair is `(backend, "name")`:

```kio {variant=package}
pkg app;

build {
  target (js, "web") {
    out "out/web/";
    baseline es2020;
    naming {
      package "web-app";
    };
  };

  target (js, "worker") {
    out "out/worker/";
    baseline es2020;
    naming {
      package "worker-app";
    };
  };
}
```

`kio build web` builds just `web`;
`kio build web worker` builds both. Names
must be unique within the build block. The backend determines the available
naming fields. Here the two npm packages are called `web-app` and
`worker-app`. Their JavaScript entry files are both called `app.js`, each
in its target’s output directory. A consumer can import either by its npm name.
The bare form `target js` is still a target named `js` using backend `js`;
`kio build js` does not select all JavaScript targets.

By default, each host target produces a package you can use as a dependency.
If your application already has a build system, it can compile the generated
sources itself. For example, add `output source` to a Go target that writes
to `internal/billing/`. Kio leaves out `go.mod`, so the enclosing application
can import the directory under its own module path. Keep your own build
files outside the generated directory. Kio replaces that directory on a rebuild.

Use `output package` or omit the field to return to the packaged layout.
The [host guides](../README.md#host-integrations) explain how to include the
sources and their runtime and typing support in each language.

Most targets need only `out` and a generation baseline. Use `naming` when a
host requires a particular name. For example, a Swift client of `pkg billing;`
normally selects the library product `Billing` in its manifest and writes
`import Billing` in its source. With `naming { product "BillingKit" }` it
selects `BillingKit` and still writes `import Billing`. To change the source
import as well, add `module "BillingAPI"` inside the same block. Each override
controls one native name. The [target field table](../../specs/package.md#per-target-keys)
lists the choices for each host language.

By default, `kio build` discovers packages beneath the current directory.
Use `--package app` (or `--pkg app`) to select the package declared in
`app.pkg.kio`; selectors are names, not paths. Both options are repeatable:
`kio build --pkg app --pkg tools web` builds `web` in each selected
package that declares it. A requested target must occur in at least one
selected package. A requested package name must identify exactly one
discovered package; if it is ambiguous, run the command from a narrower
directory. Each package option takes one name and applies to all requested
targets, even when it appears between them: `kio build --pkg app web --pkg tools
worker` selects the same builds as `kio build --pkg app --pkg tools web worker`.
Use `--` before a target name beginning with a hyphen, as in
`kio build -- --help`. Target names that look like paths are still names;
package selection never interprets a directory or file path.

Give targets separate output directories, such as `out/js` and `out/rust`.
Kio rejects outputs that coincide, contain each other, or contain a known
source or configuration file. This applies across packages built together.
For example, building one target into `out/Render` and one into `out/render`
warns on a filesystem that distinguishes the names. On a filesystem where they
refer to the same directory, the build fails before either target publishes its
artifacts. Kio briefly creates a temporary file in each selected output directory
to check the actual destination. Selecting either target alone produces no
portability warning. A build replaces the contents of its output directory
even on a cache hit, so keep unrelated files outside it.

To debug a host integration, add `runtime_checks host_boundary` to a `js`, `ts` or
`python` target. You can keep a second target for the same language with
checks off. Give it a different name and output directory.
See [checked host calls](../../specs/backends/README.md#checked-host-calls).

## Removing generated files

To see which directories a cleanup would remove, run it with `--dry-run`.

```sh
kio clean build --dry-run
kio clean doc --dry-run
```

You can narrow the selection just as you would for a build. For example,
`kio clean build web` removes the output of a target named `web`.
`kio clean doc --format=html` removes the HTML site and leaves Markdown
output in place. Neither command clears the package cache or dependencies.
Bare `kio clean` prints help.

**Keep your own files outside generated directories.** Rebuilding and
cleaning can both delete everything in a selected directory, including
edits, backups and files added by other tools. This applies on cache hits
too. Run `kio build --check` or `kio doc build --check` to see what differs
before you rebuild.

Kio writes `.kio-generated` in each output directory. It identifies the
package and target or documentation format. If the marker is missing or
doesn’t match, Kio leaves the nonempty directory alone. Move it aside,
build again and check whether you need to keep any of the old files.

## See also

- [`specs/package.md`](../../specs/package.md) — package files, the bridge
  block, host declarations, source forms, and the build block.
- [`specs/grammar.md` § Package files](../../specs/grammar.md#package-files)
  — grammar productions.
