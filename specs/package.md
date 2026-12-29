# Kio packages

A package is Kio's hosted compilation unit: a named collection of local Kio
module trees plus one package file. The package file declares build
configuration and a single `bridge { ... }` block of module-path globs that
selects which of the package's modules form its contract with the host.

A package is not a module. A module is a namespace and typechecking unit. The
capabilities a package needs from its host, and the entries it offers back, are
declared as ordinary items inside modules — `host type` / `host fn`
declarations for what the host must supply, `pub` items for what the host may
call. The package file only names, with module globs, which modules
participate in the host boundary; the env and export surfaces are *derived*
from the matched modules, not enumerated in the package file.

For language syntax and semantics, see [`language.md`](language.md). For the
package-file and module grammar productions, see
[`grammar.md` § Package files](grammar.md#package-files).

## File types

A package directory contains:

- **`<name>.pkg.kio`** — the package file. Exactly one per package. Begins
  with `pkg <name>;`, where `<name>` is the filename stem. Carries the
  optional `build` block and the optional single `bridge { ... }` block.
- **`src/`** — the package's own modules. For example,
  `src/tax/rates.kio` declares `mod tax/rates;`.
- **`deps/remapped/<local>/`** — modules supplied by the dependency
  declared in `<local>.dep.kio`. For example, `deps/remapped/money/currency.kio`
  declares `mod money/currency;`.
- **`deps/orig/<local>/`** — the dependency's modules before applying this
  package's rules. Only dependency commands read these copies as inputs to
  [remapping](cli.md#kio-dep-remap---dry-run---prune-name).
- **`<pkg>.sig.kio`** — the optional compatibility changelog (at most one per
  package, at the package root), recording the contract surface version by
  version; maintained by `kio sig` (see [§ Compatibility](#compatibility) and
  [`versioning.md`](versioning.md)). Despite the `.kio` suffix it is **not** a
  source module and is excluded from module discovery.
- **`<local>.dep.kio`** — a dependency-declaration file (one per direct
  dependency, at the package root), declaring one cross-package dependency and
  where to fetch it. Like `<pkg>.sig.kio`, despite the `.kio` suffix it is
  **not** a source module and is excluded from module discovery. See
  [§ Dependency files](#dependency-files).
- **`<local>.lock.kio`** — a dependency lock file (one per remote `git`
  dependency, beside its `<local>.dep.kio`), pinning the exact commit the
  dependency's `ref` resolved to. It is committed to version control and, despite
  the `.kio` suffix, is **not** a source module and is excluded from module
  discovery. See [§ Dependency files](#dependency-files).

## Module-name rules

A package begins at the directory containing its `*.pkg.kio` file.
Kio searches recursively under `src/` and each declared dependency's
directory in `deps/remapped/`. A nested package starts a separate tree.
A regular `.kio` file elsewhere, such as a program in a documentation
example, does not belong to the package. The suffixes `.pkg.kio`,
`.sig.kio`, `.dep.kio` and `.lock.kio` are reserved for metadata.

Strip `src/` or `deps/remapped/` and the final `.kio` to obtain the
module path. The declaration `mod <path>;` must match this path exactly.
A mismatch is a parse error (exit code `11`). A module may have the same
name as its package. A root module has a single path segment.

Membership depends on the package boundaries, dependency declarations
and file paths. Adding an item to a module cannot change which modules
belong to the package or introduce a new import into another module.

## Package file

The package file starts with its required header, followed by optional `build`
and `bridge` blocks in either order. Its canonical formatting is:

```kio
pkg app;

build {
  cache "out/.kio-cache/";

  target js {
    out "out/js/";
  }
}

bridge {
  app;
  app/**;
}
```

The formatter's canonical order is:

1. `pkg <name>;`
2. optional `build { ... }`
3. optional `bridge { ... }`

A package file declares no host items and no `import` clauses. The host boundary
lives in modules: a module declares what it needs from the host with
`host type` / `host fn` items and what it offers with ordinary `pub` items
(see [`language.md` § The host boundary](language.md#the-host-boundary)). The
package file's only job beyond build configuration is to name, with module
globs, which modules participate.

## Host declarations

A module declares the capabilities it needs from its host with `host type` and
`host fn` items, and what it offers back with ordinary `pub` items:

```kio
mod app;

host type String role(str);
host type Token;
host fn print(s: String);
```

`host type` / `host fn` are signature-only declarations — no body; the host
fills them in at invocation. They are always public. A single optional `pub` may precede or
follow `host`. Ordinary lexical scoping applies: a host item's
signature names types brought into scope by `import`, and another module reaches
a host item through a plain `import`. There is no env block, no role-priority or
override system, and no root-to-submodule inheritance — a `host` item is an
ordinary scoped declaration. The full declaration form is in
[`language.md` § The host boundary](language.md#the-host-boundary).

A roleless `host type` may declare ordinary kind-`*` type parameters. It may
not bind a higher-kinded parameter; `host type Wrapper[*F];` is a type error.

### Roles

A `host type` declaration may carry `role(...)` — one of `i8`, `i16`,
`i32`, `i64`, `i128`, `u8`, `u16`, `u32`, `u64`, `u128`, `f32`, `f64`,
`bool`, or `str`.

A role-bearing host type has no type parameters. Parameterized host types are
roleless and their parameters have kind `*`; combining a type-parameter list
with `role(...)` is a type error.

Roles govern literal admission. Integer syntax admits integer roles; float
syntax requires a decimal point and admits float roles. Boolean and string
syntax admit their corresponding roles. An explicit literal annotation or
concrete contextual inference determines the exact carrier. Multiple visible
types may share a role: their availability never selects an unresolved
literal. See [`language.md` § Literals](language.md#literals).

Host types are opaque inside Kio code. Structural typing does not cross a host
type boundary; values move in or out through host functions.

The Rust backend renders each `role(str)` value in owned form at every
occurrence.

## The bridge block

The `bridge { ... }` block is a `;`-separated list of module-path globs —
module paths spelled as in an `import` statement, extended with `*` and `**`
shell-glob wildcards. `*` matches a single path segment; `**` matches a whole
subtree (zero or more segments).

```kio
bridge {
  app;
  app/**;
  util/**
}
```

The bridge selects **modules**, and the host boundary is derived from them:
from each matched module, every `pub host` item becomes a host requirement (the
**env** — what the host must supply), every other public callable becomes a
host-invocable entry (an **export** — what the host may call), and public type
declarations contribute the type surface those callables use. Adding a
`host fn` or a `pub fn` to a matched module grows the corresponding surface
automatically; there is no item-by-item ledger in the package file. Entries
keep their module namespace, so `a/main.main` and `b/main.main` are distinct
host entries even though both leaf names are `main`; there is no export rename.
A module that no glob matches is internal to the package and never reaches the
host.

A plain-public nominal type publishes its nominal identity, while its constructor
and projector are independent capabilities. For a bridged module, the four
possible member states are:

| Constructor | Projector | Host surface |
| --- | --- | --- |
| private or `pub(path)` | private or `pub(path)` | nominal type only |
| `pub` | private or `pub(path)` | nominal type and constructor |
| private or `pub(path)` | `pub` | nominal type and projector |
| `pub` | `pub` | nominal type, constructor, and projector |

These rows assume the outer newtype is plain `pub`. A private or
`pub(path)`-scoped outer newtype contributes no host capability regardless of
its members' markers: a member's effective visibility is the intersection of
the outer and member visibility. In particular, a nominal-only newtype may
cross other public function signatures without revealing how to construct,
project, or represent its payload.

Three well-formedness rules keep the exposed contract self-contained, and a
fourth catches typos:

- **Module completeness.** If a bridged module reaches a `host` item in another
  module, that other module must also be matched by some glob — otherwise the
  generated interface would hide a requirement the host has to satisfy.
- **Type closure.** Every named type reached through a host requirement or
  callable export signature must itself be exposed (its module matched by a
  glob and the type plain `pub`), recursively through functions, sums,
  products, type arguments, and transparent aliases, down to primitives and
  `__intrinsics__` types (which are exempt). A public transparent alias exposes
  its body, so the body's dependencies are part of this closure. A public
  newtype instead exposes an opaque nominal identity: its payload is part of
  the closure only when a plain-public constructor or projector exposes that
  payload in the member's callable signature. Publishing the outer newtype
  alone, or mentioning that nominal type in another export, does not traverse
  the payload. This is the Rust E0446 analogue — it makes the exposed interface
  stand on its own without breaking nominal opacity, the property the
  dynamic-loading goal wants.
- **Duplicate export.** Two bridged exports may not share the same
  module-qualified path. Because entries keep their module namespace, the only
  way to collide is two same-leaf exports in one module, which is independently
  invalid as a duplicate declaration.
- **Dead glob.** A glob that matches no module is rejected as an almost-certain
  typo.

Dead glob, module completeness, and type closure are reported as bridge errors
(exit code `20` — see [`exit-codes.md`](exit-codes.md)): dead glob and module
completeness at the glob / module-header span, and type closure at the offending
signature. A same-qualified-path duplicate is a same-module duplicate
declaration (exit code `13` when that diagnostic is reported), so a valid
resolved module tree cannot present one to bridge validation.

## Compatibility

The `bridge { ... }` block, together with the host and `pub` items the matched
modules declare, defines a package's **contract surface**: the env items a host
must supply, the exports a host may call, the public nominal identities and
member capabilities, and the transitive closure of every type their exposed
signatures reach. This surface is the unit of compatibility. A newtype's
capabilities come only from the outer and member visibility markers written on
that declaration, so adding an unrelated declaration to any module cannot
alter them. The module-body open-world property does *not* cover changes to the
bridge selection or those visibility markers (see
[`language.md` § Open-world design](language.md#open-world-design)) — changing
what lives on the contract surface is a **versioning event**.

How the surface may evolve, and how a host or downstream consumer decides
whether a newer package is still compatible, is specified in
[`versioning.md`](versioning.md). In brief: the env side is contravariant (a
host requirement may be dropped but not added) and the export side is covariant
(an export may be added but not removed); a retained item whose normalized type
changes, or a removal that strands a type still referenced by a retained
signature, is breaking. A package records its contract surface version by
version in a changelog file at the package root, `<pkg>.sig.kio`, maintained by
the `kio sig` tooling ([`versioning.md` § The `kio sig`
command](versioning.md#the-kio-sig-command)). The changelog is backend-independent
and is a committed build input for any backend that re-emits deprecated host
items (see [`backends/README.md` § Deprecated host
items](backends/README.md#deprecated-host-items)).

The same contract surface is what a host **contract-matches at load time**
when it loads the package dynamically rather than linking it at build time:
the surface a build-time host links against and the surface a runtime host
checks an image against are the same `bridge`-derived surface. Before any guest
binding is evaluated, every required host type and function is matched by exact
declaring-module and local-name identity against the host adapter's offered
inventory; type descriptors retain parameter kinds or role metadata, and
function descriptors retain their canonical resolved signatures. Canonical
signatures expand transparent aliases, alpha-normalize binders, and fully
qualify nominal and host identities. Each function requirement pairs that
descriptor with the ordered number of runtime values in each right-spine
application group, derived directly from the resolved type shape rather than
reparsed from the canonical signature text; a whole unit group contributes
zero values. The group sequence is nonempty and every count is nonnegative; an
invalid binding is a diagnostic when required-adapter preflight or an explicit
callback lookup makes it authoritative. Unrelated extra offerings are accepted.
A missing requirement, a same-identity descriptor
mismatch, or a function group-shape mismatch is an instantiation diagnostic.
Adding an unrelated declaration cannot retarget an existing requirement;
adding a host declaration to the selected contract surface deliberately expands
that versioned requirement set. Loading
trusts the image's function bodies exactly as build-time linking trusts a
compiled artifact — the loader does not run the Kio' typechecker. The emitted
image is therefore trusted precompiled input rather than source validated by
the loader; successful loading is not a body-typing judgment. The
`<pkg>.sig.kio` changelog is a versioning record, not a load-time input.
Runtime loading is delivered by an ordinary Kio package rather than a
language feature — worked through in the [`dyn_load_prime` case
study](../docs/poc/dyn_load_prime.md) and [Loading Kio' packages at
runtime](../docs/guides/dynamic-loading.md).

## Dependency files

A package depends on another package by declaring it in a dependency file at the
package root. Each direct dependency gets its own `<local>.dep.kio` file; the
filename stem is the dependency's **local name**. Like `<pkg>.sig.kio`, a
dependency file carries the `.kio` extension but is not a source module and is
excluded from module discovery. For the file grammar, see
[`grammar.md` § Dependency file](grammar.md#dependency-file-depkio).

```kio
// foobar.dep.kio
dep foobar;

source {
  path "../foobar/foobar.pkg.kio"
}
```

**The local name is a consumer-chosen alias.** The stem (`foobar` above, matched
by the `dep <local>;` header) is the name *this* package gives the
dependency, not necessarily the dependency's own package name. The consumer
picks it, so two dependencies that happen to share an internal package name can
still be told apart by distinct local names.

**The `source` block names where the dependency comes from.** Two source forms
are admitted, and a `source` block declares **exactly one** of them:

- A local **`path`**: a relative, `/`-separated filesystem path (it may climb
  `../`) naming the dependency's `*.pkg.kio` file, resolved against the
  consumer's package root. A path that resolves to anything other than an
  existing `*.pkg.kio` file is a dependency error (exit code `30` — see
  [`exit-codes.md`](exit-codes.md)).
- A **`git`** + **`ref`** pair, optionally with a repository-relative **`path`**:
  `git "<url>";` names a git clone URL
  (`file://`, `https://`, `git@…`, …) and `ref "<rev>"` names a single revision
  designator that git resolves uniformly — a branch name, a tag, or a commit SHA.
  Both keys are required; a `git` without a `ref` (or a `ref` without a `git`) is
  a parse error. Each key may appear once, in any order. A string `path`
  selects an exact package manifest in the checkout. Writing `path ()`
  has the same effect as omitting `path`.

```kio
// foobar.dep.kio — one package in a git repository
dep foobar;

source {
  git "https://example.com/foobar.git";
  ref "main";
  path "packages/foobar/foobar.pkg.kio"
}
```

**A git dependency is fetched and pinned.** Resolving a `git` source clones the
repository into the [per-user Git cache](cli.md#kio-cache-path), keyed by the URL,
checks out the commit the `ref` resolves to, and locates the `*.pkg.kio` in the
checked-out tree — which then re-roots exactly like a local `path` dependency.
With `path ()` or without `path`, discovery requires a unique package manifest
among files at the checkout root and one directory level below it. With a
string `path`, only that
manifest is selected: a missing or invalid target never falls back to discovery.
The selector uses relative `/`-separated syntax; rooted, drive-qualified, and
backslash-separated spellings are parse errors (exit code `11`). The target
must resolve to an existing `*.pkg.kio` file inside the checkout, not a directory.
Containment is checked after resolving symlinks, without changing their meaning
by first collapsing `..`; an escaped, missing, or wrong-kind target is a
dependency error at the selector, before writing its first lock or materialized
tree. Ordinary `.` and within-checkout `..` components are admitted.

Subsequent dependency fetches reuse the clone rather than cloning it again. A failure
to clone, resolve the ref, or find a single `*.pkg.kio` is a dependency error
(exit code `30`).

**The lock file pins the resolved commit and the dependency's contract digest.**
On the first resolve of a `git` dependency, the exact commit the `ref` resolved
to — and the dependency's **contract-surface digest** at that commit — are
recorded in a `<local>.lock.kio` file beside the `<local>.dep.kio` (same stem):

```kio
// foobar.lock.kio
lock foobar;

resolved {
  git "https://example.com/foobar.git";
  ref "main";
  path "packages/foobar/foobar.pkg.kio";
  commit "0123456789abcdef0123456789abcdef01234567";
  sig "3f9c1e…"
}
```

When the lock file is present, resolution checks out the **locked commit** and
never re-resolves the `ref` — so a floating ref (`main`) still produces a
reproducible build. The lock file is **committed to version control** (it is the
pin), as is the materialized module tree it gates (the consumer commits its
dependency's materialized closure — see *Materialization is committed* below). A
lock file whose recorded `git` URL, `ref`, or optional `path` no longer matches
the `<local>.dep.kio` is stale — a dependency error; use `kio dep update` to
adopt the declaration, or restore it. The exact declared path is part of source
identity: adding, removing, or changing it makes a pin stale, even if the same
manifest or commit would result. Pathless declarations keep pathless locks;
both omission and `path ()` select that same absence. Neither spelling
records a discovered manifest path.
The repository cache remains keyed by URL and each checkout by commit; multiple
aliases selecting different packages share that checkout but have independent
locks, contract digests, and materialized module trees.

The `sig` is a canonical hash of the dependency's contract surface at the pinned
commit — its **sealed** contract when the dependency ships a `<pkg>.sig.kio`
(see [`versioning.md`](versioning.md)), or its bridge-reachable live surface
when it does not. It is what lets `kio dep update` tell whether advancing a
floating `ref` would adopt a contract-surface change, and whether that change is
compatible (see [`cli.md` § `kio dep update`](cli.md#kio-dep-update) and
[`versioning.md` § Git-dependency contract gate](versioning.md#git-dependency-contract-gate)).

**A dependency is a re-rooted package.** The dependency is an ordinary Kio
package. Depending on it means resolving its `*.pkg.kio`, then **re-rooting its
module tree under the local name**: the local name becomes a synthetic leading
module segment, so the dependency's `mod app;` is reachable as `foobar/app`,
its `mod app/io;` as `foobar/app/io`, and so on. The whole dependency tree
nests beneath the one `foobar` root, which keeps every dependency namespaced —
two dependencies, or a dependency and a local module, can never collide on a
module path.

**Importing from a dependency.** The dependency's `pub` items are importable
under the re-rooted path, with the ordinary `import` forms:

```kio
import foobar/app {fn greet}
import foobar/app as fb;
```

**Rehosting a dependency's host items.** A dependency module may declare `host`
items — types and functions the *host* must supply. Re-rooted under the
consumer, those items move to `<local>/<mod>`, where the consumer's host (its
bridge env, or a test runner's protocol) does not supply them — so they would
surface as extra, unsatisfiable host requirements. A `rehost` statement rebinds
them onto a consumer module that provides replacements:

```kio
// foobar.dep.kio
dep foobar;

source {
  path "../foobar/foobar.pkg.kio"
}

rehost foobar/io to testapi/io;
```

`rehost <local>/<mod> to <consumer>/<mod>;` names a re-rooted dependency module
(`<local>/<mod>`, with the dependency's local name as its leading segment) and a
consumer module providing replacements. During materialization, the rewrite is
**local to the named module**: every `host` item it declares is replaced in
place by an ordinary item that forwards to the consumer module. A `host type` T
becomes a transparent alias `pub type T = <consumer>.T`. If the source host type
declares a role, the replacement must resolve to a host type with that same
role. Transparent aliases inherit their terminal host type's role. Missing or
different roles are dependency errors checked before publishing the rewritten
dependency, including on a preview or when the output is current. A roleless source type
imposes no literal-role requirement. A `host fn` f becomes a forwarding wrapper
`pub fn f(..) -> R { <consumer>.f(..) }`. The wrapper applies each type and
value group in order, including empty value groups. For example, a declaration
with parameters `[A](x: A)[B](y: B)` calls `<consumer>.f[A](x)[B](y)`.
If a later group reuses a name, the wrapper gives the two parameters distinct
names so it can pass both. The same rule applies to the arguments of a
generated type alias. The rebound items stay exported, so a module that
imports them keeps its import unchanged. The consumer module must export
an item of a compatible type for each rebound name. The rebound aliases and functions also undergo ordinary
typechecking. A dependency file may carry any number of `rehost` statements — one per
dependency module to rebind; `kio fmt` sorts them after the `source` block.
Any second selector for the same source module is a dependency error, even
when both statements name the same target. It is rejected before that
dependency's materialized tree is written; selectors for distinct source
modules remain valid.

### Retyping a dependency's newtypes

Nominal types are **identity-exact**:
a `newtype` is identified by its `(module, name)`, so two re-rooted copies of
the same `newtype` — the same type reached through two different dependency
paths (a diamond) — are *distinct* types and cannot mix. A `retype` statement
collapses one copy onto another, the `newtype` analogue of `rehost`:

```kio
// widget.dep.kio — `widget` re-exports a `Tag` it shares with `core`
dep widget;

source {
  path "../widget/widget.pkg.kio"
}

retype widget/store to core/store;
```

#### Retype selection and shared identity

`retype <local>/<mod> to <to>/<mod>;` names a re-rooted dependency module
(`<local>/<mod>`, with the dependency's local name as its leading segment) and a
counterpart module — another dependency's module or one of the consumer's own —
that declares the same-named `newtype`s. During materialization, every `newtype`
the named dependency module declares is removed and rebound to the counterpart's,
so the dependency's code (its constructors, projectors, and payload references)
binds to the one shared nominal type instead of its own re-rooted copy. The
rebinding **preserves the export surface**: a `newtype` that was `pub` stays
importable from the module that originally declared it (every `pub` item is
importable — see *No sealing* below), re-exported as a transparent alias to the
counterpart so it keeps the shared identity. Public and scoped heads are
replaced by ordinary positional type aliases at their original declaration
slots, through a fresh qualified counterpart import; no selective import
duplicates those local bindings. Private selected heads are removed and
selectively imported instead. Residual recursive groups are partitioned after
these replacements, preserving the scope needed by retained declarations.
A **per-type** form restricts the
remap to a single `newtype`, written with a trailing `.<Name>` on **both** sides:
`retype <local>/<mod>.Tag to <to>/<mod>.Tag;`. Omitting `.<Name>` remaps every
`newtype` under the module. Kio follows a chain separately for each selected type. For example, if
`retype a/api to b/api;` and `retype b/api to common;` both select `Token`,
then `a/api.Token` and `b/api.Token` both refer directly to `common.Token`.
If `b/api` also re-exports `Pair` through an ordinary alias, the second rule
does not select it.
A remap of `a/api.Pair` to `b/api.Pair` keeps that alias, even if `common`
declares a type called `Pair`.

#### Retyping nominal entries

Entries in compact type declarations and separately written nominal entries
are selectable by the same exact nominal identity. A selected entry may map
to a same-named counterpart regardless of which of those declaration forms
introduced either entry. The counterpart must meet the ordinary shape and
visibility requirements below. For an affected named compact declaration,
materialization preserves its product or sum alias at the original position;
selected entries refer to the shared nominal and unselected entries retain
their own identities. Remaining recursive members use the ordinary minimal
recursive partition. Other declarations and function bodies are not rewritten
for this decomposition.

#### Disjoint selectors and visibility

The statements form a **partial function from exact source newtypes**. A
module-form statement first expands over the newtypes its source module
actually declares; no later module-form or per-type statement may select any
of those exact `(module, name)` identities again. Exact duplicates,
same-target repetitions, and module/per-type overlaps are all dependency
errors, independent of statement order. The materializer diagnoses the later
selector together with the first before writing the affected dependency tree.
Disjoint per-type selectors from one module remain valid.

The counterpart must preserve the source declaration's importable surface
under ordinary visibility, including `pub(path)` ancestry. Each selective
import introduced or redirected by the remap must name an ordinarily
importable declaration at that materialized use; a private lexical import in
the target module does not export the imported name. Qualified consumers keep
access through the source module's visibility-preserving alias. These
visibility obligations are checked before writing or pruning the affected
dependency's module tree, including previews and already-up-to-date fetches.
Following a chain to its final declaration cannot bypass these checks on
the written target. Visibility failure is a dependency error (exit code
`30`). Kio also checks the imports introduced by `rehost` and `retype` against the
modules that would be present after the command. If one of those imports
forms a [module cycle](language.md#module-system), Kio reports a dependency
error before replacing the affected modules. Two dependencies can use each
other as long as their modules do not form a cycle.

These checks do not make dependency commands atomic across other validation
failures, other dependencies, or lockfile updates.

Each public or scoped constructor and projector must keep its name on the
counterpart's corresponding role, with visibility covering the source member's
effective visibility. A member's effective visibility is the intersection of
its own visibility and its enclosing newtype's visibility: a public member of
a private newtype remains private, and a public member of a scoped newtype is
scoped. These interface failures are also dependency errors (exit code `30`)
checked before writing or pruning the affected tree. Private member names and
access are not checked by fetch; when a retained use becomes invalid, ordinary
`kio check` or `kio build` diagnoses it.

#### Counterpart shape

Each remap is checked at materialization: the counterpart must declare a
**same-named** `newtype` (`from`'s newtypes ⊆ `to`'s). A re-export through
an [identity alias](prime.md#the-newtype-primitive) must pass each type parameter
once, in order. For example, `pub type Pair[A][A] = p.Pair[A][A];` passes the
second parameter twice and cannot supply the counterpart.

Both declarations must have the **same type-parameter shape**. Universal
and existential binder counts both match,
and corresponding binders have the same effective kind. A `Box[A]` is not
interchangeable with either `Box[A][B]` or `Box[*F]`, because its use sites
apply a different arity or kind. The payload must be **structurally
congruent** — the outer nominal
boundary is unwrapped and the payloads are compared modulo module paths. A
**host-type** leaf matches its same-named counterpart by name (a host primitive
is the same however it is re-exported / rehosted); any other **nominal** leaf —
a nominal type or a `type` alias — must match by **identity**
(its declaring `(module, name)`, following transparent aliases and re-imports to
the type it resolves to), unless this same `retype` is also collapsing it (then
the two sides' same-named copies match by redirect). The structural constructors
`&` / `|` / `->` / `.` / `!` — and a `[..]` binder, whose bound variables and
effective kinds align positionally — must align. A missing counterpart, a
parameter-shape mismatch, or an incongruent payload is a dependency error
(exit code `30`) — a clean
materialize-time diagnostic, not a downstream typecheck failure. A dependency
file may carry any number of pairwise-disjoint `retype` statements; `kio fmt`
sorts them after the `rehost` statements.

### Dependency names and materialized source

**Open-world collision rule.** A dependency only *adds* an importable
`<local>/…` module root; it never changes the meaning of an existing module. The
one hazard is the local name colliding with one of the consumer's own root
modules, which would make `import <local>/…;` ambiguous. So **a dependency's local
name must not equal the first path segment of any of the consumer package's own
modules**; a collision is a dependency error (exit code `30`). Given that rule,
`import <local>/…;` resolves unambiguously — a first segment that names a declared
dependency resolves in that dependency's re-rooted tree, otherwise it resolves
in the consumer's own modules. The open-world argument is stated in
[`language.md` § Open-world design](language.md#open-world-design).

**Materialization is committed.** Fetch and update save two trees for
each selected dependency. For example, if `money` supplies the module
`currency`, the consumer commits both of these files alongside
`money.dep.kio` and any `money.lock.kio`.

| File | Contents |
| --- | --- |
| `deps/orig/money/currency.kio` | The provider's source, with `mod currency;` |
| `deps/remapped/money/currency.kio` | The formatted module with `mod money/currency;` and the consumer's `rehost` and `retype` rules applied |

A fresh checkout builds offline. Checking, testing and building use the
remapped tree. After changing a rule, run
[`kio dep remap`](cli.md#kio-dep-remap---dry-run---prune-name) to regenerate
that tree from the originals without consulting the upstream package.

A local dependency must name a different package. A parent directory
can supply a package of its own. Dependency commands protect declared
inputs, including the paths used to reach them through links. An output
directory must be a real directory. A refresh replaces a link at a
generated file's location with a regular file and leaves the link's
target alone. Cleanup can unlink a selected dependency directory itself
without following it. Neither operation descends into a nested package.

If paths are separate here but could overlap on another filesystem,
the command issues a [portability warning](#filesystem-path-conflicts).

**Boundaries.** A dependency is **direct** — resolved in a single,
non-recursive step — from a local `path` or a remote `git` source:

- **No archive source.** The `path` and `git` source forms are the only
  dependency sources.
- **Transitive dependencies.** Fetch uses the modules the provider ships,
  including its declared dependencies' remapped modules. For example, if
  `money` depends on `units`, the consumer saves `units/scale.kio` in
  `deps/orig/money/units/scale.kio` and imports the remapped module as
  `money/units/scale`. Kio does not fetch `units` again. A missing module
  surfaces as an unresolved import. Use `retype` to share a newtype
  reached through two dependencies.
- **No sealing.** Every `pub` item in every dependency module is importable by
  the consumer; a non-bridged dependency module is present and open, and the
  dependency's bridge exports place no restriction on the consumer-visible
  surface.
- **Host items rebind only through `rehost`.** A dependency's `host` items are
  merged into the consumer package as ordinary module items; an explicit
  `rehost` statement (see *Rehosting a dependency's host items* above) is the
  only mechanism that rebinds a dependency module's host items onto a consumer
  provider. Nothing folds a dependency's residual env requirements into the
  consumer's contract surface implicitly — an unrebound host item stays a host
  requirement the consumer's host must supply.

## Filesystem path conflicts

When a package command protects sources or checks that outputs are separate,
it compares paths on the filesystem where the command runs. A directory can
have several names, including names reached through symlinks. Before changing
files, the command can identify an output directory by creating a temporary
file there and looking it up through the other path. If a necessary filesystem
operation fails, the diagnostic identifies the operation and path. A read-only
preview reports any relevant comparison that it must defer until the actual
command. The checks apply to paths as they exist during the command and assume
that another process does not move them concurrently.

Portability warnings cover paths that are distinct here but could overlap on
another filesystem. To compare their spellings, Kio applies Unicode canonical
normalization and full default case folding (Unicode 18.0) to each component.
Non-Unicode components retain their exact native spelling. A match under this
comparison alone is sufficient only for a warning.

## Build target files

The package file's optional `build { ... }` block configures compilation
targets. It may precede or follow `bridge` after `pkg <name>;`.

```kio
pkg mypkg;

build {
  cache "out/.kio-cache/";

  docs {
    md_src "docs";
    support "poc-macros";
    md_out "out/docs-md/";
    html_out "out/docs/"
  };

  target js {
    out "out/js/"
  };

  target rust {
    out "out/rust/";
    naming { crate "my_kiopkg" }
  }
}
```

`cache` is optional. A string path enables package caches under that
directory; `()` disables caching. When absent, it defaults to `cache ();`.

Configuration values admit ordinary repeated grouping parentheses:
`cache (("out/.kio-cache/"))` has the same meaning as the ungrouped string,
and `cache (())` disables caching. Grouping also applies to string values in
target headers, dependency sources, and dependency locks. It does not admit
calls, operators, or other expressions in configuration values. `kio fmt`
removes redundant grouping while preserving comments.

Entries inside `build`, `docs`, and each `target` block may be written in any
order. Singular entries cannot be duplicated. Repeated `target` and `support`
entries retain their relative order; [`style.md`](style.md) specifies canonical
placement of the different entry kinds.

`docs` is optional and points `kio doc` at the package documentation tree.
`md_src` is required when the docs block is present; `support` is repeatable;
`md_out` and `html_out` control the output formats. A directory path enables
that format. The value `()` disables it. Omitting `md_out` leaves Markdown
disabled. Omitting `html_out` enables HTML at `out/docs/`. The formatter
preserves both omitted fields and explicit settings.

Keep the Markdown source tree separate from every output directory.
For example, `md_src "guide"` works with the default
HTML output at `out/docs/`. With `md_src "."`, direct the outputs outside the
package or disable them.

Each target block names one backend and has one target name. A bare header
such as `target js { ... }` uses `js` for both. A paired header separates them:

```kio
target (js, "web") { out "out/web/" }
target (js, "worker") { out "out/worker/" }
```

The backend comes first; the target name is a string literal. Names must be
unique within the build block, including bare/paired collisions. Multiple
targets may use the same backend, even with the same artifact namespace,
provided their output directories are separate. `kio build web` selects the
target named `web`, not every target using the JavaScript backend. Target
names select builds. Each host target derives its native names from the Kio
package and accepts the overrides listed below. There is no `backend` field inside a target body.
Every string literal is an admissible target name; names are opaque labels,
not filesystem paths. The CLI accepts them as positional arguments; use `--`
before a name beginning with a hyphen.

The `out` key is
**required** in every target block and names the target's output directory;
it is the universally meaningful target key, and other keys are
backend-specific. `out` must be a path **relative** to the package root —
an absolute path is rejected as a build error.

Every package output directory must be separate from every other one.
This includes all declared code targets and every enabled documentation
format, including its default path. Directories overlap if they are equal
or one contains the other. Selecting a single target or format does not
relax this rule. For example, a package cannot use `out/` for JavaScript
and `out/docs/` for HTML.

Keep generated outputs and caches outside the package's `src/` and
`deps/` directories, even when those directories do not exist yet.
A package nested under `src/` owns its own sources and outputs.
For example, a package at `src/lib/lib.pkg.kio` can build into
`src/lib/out/` when built alone or together with its parent.

Package analysis checks the declarations before reusing cached results.
It can reject a conflict without creating the directories. A builder also
checks the layout across the packages in the build and verifies any aliases
that only become visible when it creates the selected directories. These
checks cover cache restores. A code output must also protect the known
input files of the selected packages, including package, dependency, lock
and signature files.

Path comparison resolves existing filesystem prefixes and normalizes remaining
relative components. Both the access path and resolved referent of an input
symlink are protected. A terminal output symlink is checked conservatively
even when replacing it would remove only the link. Before publishing any
artifacts, the build prepares the selected output directories
and checks their relationship on the actual filesystem. A temporary file created
exclusively in an output directory identifies it through alternate access paths,
including from the ancestors of a known input. The build removes its temporary
files before emission or cache restore. A failure to prepare a directory is a
build error and identifies the filesystem operation that failed.

A successful build warns when two selected output paths are equal or nested
under component-wise Unicode canonical caseless matching, even on a filesystem
that stores them separately. For example, `out/Report` and `out/report`
produce a portability warning on a case-sensitive filesystem and conflict on
one that equates the two spellings. Selecting just one target suppresses
the portability warning. An actual conflict still fails the build.
The spelling comparison follows the [filesystem path rules](#filesystem-path-conflicts).

### Generated directories

Each code target and enabled documentation format owns its whole output
directory. A build or cleanup may use a missing or empty directory. In an
existing nonempty directory it requires a regular `.kio-generated` file
matching the package and the selected backend and target name or documentation
format. A discovery marker alone is insufficient. Move an unmarked directory
aside before rebuilding. A terminal symlink is replaced or removed as a link.
The operation never clears its referent.

Check the selection before replacing or removing its contents. Protect
package roots and their ancestors, the working directory, declared caches,
documentation inputs and unselected outputs. Relative output paths outside
the package root remain valid when they satisfy these checks.

Write the marker before the generated files. A cache restore must use the
current package and target identity. A rebuild replaces everything in
the selected directory, including edits, stale files and backups.
`kio clean build` and `kio clean doc` remove the selected directories
under the same rules. Both build comparisons include the marker.

The build block is local to the package. A package file with no build block
declares no compilation targets, and `kio build` exits at the build-error
category.

### Per-target keys

- **`output`** *(every host backend)* — selects who supplies the native
  package description. Omission and `output package` produce
  the complete native package. With `output source` the host supplies its
  own build and dependency identity. See each backend's **Output layout**
  for the exact files and module boundaries.
  Both modes retain runtime and typing support, the generated directory
  marker, the generation baseline and the same public host interface.
  Both use the same dedicated `out` directory rules. Rebuilding in source
  mode removes previously generated package files, including a nested `go.mod`.

  Explicit `naming` values must have valid native syntax in either mode.
  Code names still apply. A name used only by the native package description
  takes effect when building in package mode. Checks and warnings for
  filenames or installation paths apply only to artifacts in the chosen
  mode. The Kio′ target rejects `output`.
- **`baseline`** *(every host backend)* — selects a generation baseline: the
  host-language/runtime requirements and public host API described by the
  backend contract. It is a bare named choice, not a toolchain download version
  or a reference to a Kio declaration. The supported concrete choices are:

  | Backend | Baseline |
  | --- | --- |
  | `js` | `es2020` |
  | `ts` | `v5_0` |
  | `python` | `v3_10` |
  | `rust` | `v1_100` |
  | `go` | `v1_27` |
  | `java` | `v21` |
  | `swift` | `v6_4` |
  | `haskell` | `ghc9_10` |

  Every host backend also accepts `latest`. Omission and
  `baseline latest` select the newest supported baseline in this Kio build's
  fixed table. Installed tools, network state, and module declarations do not
  participate in selection. `kio fmt` writes the selected concrete name when
  the field is absent. An explicit `latest` stays floating, and a concrete
  name stays unchanged. Grouping such as `baseline ((v1_100))` is transparent;
  quoted strings are rejected. Unknown well-formed names and duplicate settings
  are build errors; an unrecognized malformed word is a parse error. Recognized
  choices are configuration words, not ordinary value identifiers. The
  `kio-prime` target has no baseline setting.

  Floating selection can advance to a generation with a different host API
  after upgrading Kio, requiring host integration changes. This applies to
  unformatted manifests that omit the field, including manifests written
  before the field was introduced. Format the manifest or write a concrete
  baseline to retain its selection. See the shared
  [generation-baseline contract](backends/README.md#generation-baselines).
- **`naming`** is an optional block on host targets. Each member takes a
  string in the native format for that name. Each omitted member has its own
  default derived from the Kio `pkg` declaration. Setting one member selects
  only that name. Each block and each of its members may occur once.
  `kio fmt` retains an explicit empty block. The Kio′ output target has no
  native naming settings.

  | Target | Names set in the block |
  | --- | --- |
  | `js`, `ts` | `package` names the npm package. |
  | `go` | `module` sets the Go module path. `package` sets the Go package declaration. |
  | `haskell` | `package` names the Cabal package and its manifest. `module` sets the Haskell module root. |
  | `java` | `artifact` sets the Maven artifact ID. Its group comes from the Kio package. `package` sets the Java package declaration. |
  | `python` | `distribution` names the installable distribution. `package` names the package imported by Python code. |
  | `rust` | `package` names the Cargo package. `crate` names the library crate. |
  | `swift` | `product` names the SwiftPM library product and the package in its manifest. `module` names the Swift target and importable module. |

  For example, with `pkg billing;`, the Swift setting
  `naming { product "BillingKit" }` lets a consumer select the product
  `BillingKit` and write `import Billing`. The setting
  `naming { module "BillingAPI" }` gives that consumer the product
  `Billing` and the import `BillingAPI`. Each backend's output layout
  specifies its native formats and defaults. [Backend specifications](backends/README.md)
- **`runtime_checks`** *(`js`, `ts` and `python`)* — `host_boundary` enables
  [checked host calls](backends/README.md#checked-host-calls).
  Omit the field or write `runtime_checks ()` for ordinary calls.
  This choice is independent of `output` and `baseline`.
- **`thread_safety`** (Rust) accepts `local` or `send_sync`. The default,
  `local`, permits single-threaded host state. Use `send_sync` to move
  package handles and callbacks between threads or share them across
  threads. This requires both `Send` and `Sync` on the host and captured
  values. Both modes run synchronously on the calling thread. See the
  [Rust thread-safety contract](backends/rust.md#thread-safety).

Per-backend output contracts live in [`backends/`](backends/).
