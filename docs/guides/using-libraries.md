# Using libraries

A Kio library is a package. You choose a local name, tell Kio where to
find the package, then import the modules you need. We'll try this with
the macro library, one of the [example packages](../../test-data/poc/).

## The minimal dependency workflow

For a new package, `kio init --starter-deps` installs the macro library
at the Git tag for your compiler's release. If you already did this, go
straight to [the imports](#re-rooted-imports).

To add a library yourself, create one `<local>.dep.kio` file at the package
root. For a nearby checkout, point `path` at the dependency's package file:

```kio {variant=dependency}
// macros.dep.kio
dep macros;

source {
  path "../libs/macros/macros.pkg.kio";
}
```

For a package inside a Git repository, provide a clone URL, a ref, and the
package manifest's path relative to that repository's root:

```kio {variant=dependency}
// macros.dep.kio
dep macros;

source {
  git "https://github.com/jdevuyst/kio/";
  ref "main";
  path "test-data/poc/macros/workdir/macros.pkg.kio";
}
```

Choose a revision that works with your compiler. The example follows `main`.
To use the library from a particular Kio release, set `ref` to its Git tag.

The filename stem, `dep` header, and local import root are all `macros`.
The dependency package's original name does not have to match it. The Git
`path` selects that exact package file inside the checkout; a standalone
`source { path "..." }` instead resolves from the consumer's package root.
Git sources without an explicit `path` use package discovery. `path ()` means
the same thing; neither spelling pins a discovered path.

Run the following command from the consumer's package root, where
`macros.dep.kio` lives.

```sh
kio dep fetch
```

Kio saves the original modules in `deps/orig/macros/`. It then **remaps**
them for your package in `deps/remapped/macros/`, adding the local name
to module paths and applying any `rehost` and `retype` rules.

For a Git source, the first fetch also writes `macros.lock.kio` with the
commit, selected path and contract digest. Later fetches use that commit.
Commit the declaration, both directories and the lock when present. A fresh
checkout can then build offline.

## Re-rooted imports

The library's `src/match.kio` declares `mod match;`. Your package uses
`deps/remapped/macros/match.kio`, which declares `mod macros/match;`.
Use that module name in your imports.

<!--kio {harness=imports_check placeholder="__INSERT_CODE_HERE__"}
bridge { kiodoc; }
mod kiodoc;
__INSERT_CODE_HERE__
-->

```kio {@imports_check}
import macros/match { macro match }
import macros/spine_macros { macro one_prod; macro widen_sum }
```

Type imports retain the original declaration identity and its literal-admission
role. For example, `import numbers {type Int as Integer; type Float}` introduces those type
identities without making them implicit literal candidates. Explicit annotations or
concrete local context determine carriers; ordinary imports do not create an
ambient role-bearing candidate pool.

Call the selected local name directly:

<!--kio {harness=inject placeholder="__INSERT_CODE_HERE__"}
mod kiodoc;

import macros/spine_macros {macro widen_sum}

__INSERT_CODE_HERE__
-->

```kio {@inject}
fn inject[A][B](value: A) -> A | B { widen_sum(value)[A | B] }
```

Importing a dependency does not automatically expose it through the consumer's
host contract. If a bridged public signature reaches dependency types or host
requirements, include the relevant re-rooted modules in the consumer's
`bridge` block. [Package files and bridges](pkg.md) covers rehosting, retyping,
contract closure, locks, and update compatibility in detail.

## Collection and value libraries

Each package below has a root user-facing module and checked demos. Several use
the host-provided `loop` capability for unbounded traversal because Kio' itself
is strongly normalizing.

- [`dict`](../../test-data/poc/dict/) is an ordered persistent dictionary based
  on a red-black tree. Callers pass an explicit key comparator; ordering is a
  dependency, not inferred from a typeclass.
- [`list`](../../test-data/poc/list/) is a generic cons list with O(1)
  constructors and accessors plus loop-driven folds and transformations.
- [`option`](../../test-data/poc/option/) represents optional values as the
  structural sum `Present[A] | .`, with constructors, folds, mapping, binding,
  and collection helpers.
- [`queue`](../../test-data/poc/queue/) is a persistent FIFO queue using the
  two-list representation, with amortized O(1) enqueue/dequeue behavior and
  explicit invariant helpers.
- [`result`](../../test-data/poc/result/) is a right-biased structural
  `Result[T][E] = T | E` with construction, folding, mapping, binding,
  recovery, and operator vocabulary.
- [`vec`](../../test-data/poc/vec/) is a persistent indexed vector backed by a
  binary digit trie, with logarithmic lookup, update, and append paths.

### Install a library

All six packages live in the Kio repository. To install `list`, create
`list.dep.kio` in your package directory.

```kio {variant=dependency}
dep list;

source {
  git "https://github.com/jdevuyst/kio/";
  ref "main";
  path "test-data/poc/list/workdir/list.pkg.kio";
}
```

For any other package in this table, name the file `<local>.dep.kio`, replace
`dep list;` with `dep <local>;`, and replace only the `path` value
with the path from its row. Keep the same Git URL and ref.

| Local name | Git `path` | Example import |
| --- | --- | --- |
| `dict` | `test-data/poc/dict/workdir/dict.pkg.kio` | `import dict/dict {type Dict; fn empty; fn insert}` |
| `list` | `test-data/poc/list/workdir/list.pkg.kio` | `import list/core {type List; fn cons; fn nil}` |
| `option` | `test-data/poc/option/workdir/option.pkg.kio` | `import option/core {type Option; fn none; fn some}` |
| `queue` | `test-data/poc/queue/workdir/queue.pkg.kio` | `import queue/core {type Queue; fn empty}` |
| `result` | `test-data/poc/result/workdir/result.pkg.kio` | `import result/result {type Result; fn ok; fn err}` |
| `vec` | `test-data/poc/vec/workdir/vec.pkg.kio` | `import vec/vec {type Vec; fn empty; fn push_back}` |

Run `kio dep fetch` in the same directory. For `list`, commit
`list.dep.kio`, `list.lock.kio`, `deps/orig/list/` and `deps/remapped/list/`.

### Import the names you need

Here are some common imports. Use the ones for the libraries you installed.

```kio {ignore}
import dict/dict {type Dict; fn empty as empty_dict; fn insert}
import list/core {type List; fn cons; fn nil}
import option/core {type Option; fn none; fn some}
import queue/core {type Queue; fn empty as empty_queue}
import queue/queue {fn enqueue}
import result/result {type Result; fn ok; fn err}
import vec/vec {type Vec; fn empty as empty_vec; fn push_back}
```

For a fallback that should run only when needed, select a macro explicitly:
`import option/core {macro or_else_lazy; macro unwrap_or_lazy}`,
`import result/result {macro or_else_lazy; macro unwrap_or_lazy; macro unwrap_err_or_lazy}`,
or `import dict/dict {macro get_or_lazy}`. Import only the names used in a
module; the option and result names coincide, so use an alias if both are needed.
For example, `unwrap_or_lazy (value) { default_value() }` extracts an option's
present value or a result's success, invoking the block only on absence or
error. `or_else_lazy` returns an alternative of the same option or result type.
Result's `unwrap_err_or_lazy` extracts the error or invokes the block on
success. `get_or_lazy (compare, dictionary, key) { default_value() }` returns
the dictionary value or invokes the block when the key is absent. The default
must have the extracted value or error type. These calls evaluate their input
and thunk-producing expression once; only the selected fallback body runs.
The corresponding eager functions and operators remain available.

### Supply host operations

For the full public interfaces, supply the following host capabilities in
their re-rooted modules, or [rehost](pkg.md#rehosting-a-dependencys-host-items-with-rehost)
them to compatible consumer declarations. Include the chosen providers in
your consumer's `bridge` block.

| Module | Host types and operations |
| --- | --- |
| `dict/dict` | `I32` (`role(i32)`); `add: (I32 & I32) -> I32`; `loop` |
| `queue/queue` | `I32` (`role(i32)`); `add_i32: (I32 & I32) -> I32`; `loop` |
| `option/option` | `String` (`role(str)`); `string_concat: (String & String) -> String`; `loop` |
| `vec/vec` | `I32` (`role(i32)`); `add`, `sub`, `mul`, `div`, `mod: (I32 & I32) -> I32`; `eq_i32`, `leq_i32`, `lt_i32: (I32 & I32) -> Bool`; `loop` |
| `result/result` | No host declarations of its own |

The `Bool` names in `list/list`, `option/option`, `queue/core`,
`result/result` and `vec/vec` and the `Flag` name in `dict/dict` are aliases.
Each refers to the Boolean host type in that library's `macros/types`
module. For example, a consumer of `list/list` can bridge `list/macros/types`
or rehost it to an existing provider of `Bool`.

Each `loop` has the same scheme, `[S][R] ((S -> (S | R)) & S) -> R`:
call the step with the current state, continue with its left result, and return
its right result. The [list consumer below](#a-list-consumer-with-host-bindings)
shows this traversal capability and all of `list`'s bindings in a complete
package.

Library dependencies can introduce further host requirements. Inspect the
selected package's actual bridge contract and include the capability providers
needed by the interfaces you expose. Rehosting shares their exact Kio type
identities with existing consumer declarations; using the same host integer
representation alone does not unify distinct Kio types. Constructors in
`option/core`, `queue/core` and `list/core` use no host operations; importing
those alone does not require traversal functions' host capabilities.

### A list consumer with host bindings

The `list/core` constructors above use no host operations. Traversal functions
in `list/list`, such as `foldl`, use the library's declared host capabilities.
For example, a consumer can total two prices represented as integer cents.
Use the `list.dep.kio` above and create `invoice.pkg.kio`:

```kio {variant=package}
pkg invoice;

bridge {
  invoice;
  list/core;
  list/list;
  list/macros/types;
}
```

Then create `src/invoice.kio`:

```kio {placeholder={"list/core":"core","list/list":"list"}}
mod invoice;

import list/core as lists;
import list/list as traversal;

pub fn subtotal(first: traversal.I32, second: traversal.I32) -> traversal.I32 {
  let prices = lists.cons(first, lists.cons(second, lists.nil[_]));
  traversal.foldl(traversal.add_i32, 0, prices);
}
```

The bridge exposes the library's host requirements under `list/list`. Supply
these bindings in the host implementation; the names below are relative to
that module:

| Binding | Type or operation |
| --- | --- |
| `I32`, `String` | Host types with roles `i32` and `str` |
| `Bool` | Alias of the host type `list/macros/types.Bool` |
| `add_i32`, `sub_i32` | `(I32 & I32) -> I32` |
| `eq_i32`, `lt_i32` | `(I32 & I32) -> Bool` |
| `loop` | `[S][R] ((S -> S \| R) & S) -> R`; continue on the left arm, return the right arm |
| `string_concat` | `(String & String) -> String` |

The `list/macros/types` bridge supplies `Bool` with `role(bool)`.

These are the bridged modules' requirements even though this particular
function only uses addition and iteration. With those bindings, calling
`subtotal(125, 250)` returns `375`. The [host integration guides](../README.md#host-integrations)
show how to supply typed host values and functions in each language. To reuse
bindings already provided by a consumer module, put
`rehost list/list to your_module;` and
`rehost list/macros/types to your_module;` in `list.dep.kio`, then bridge
that provider;
[rehosting](pkg.md#rehosting-a-dependencys-host-items-with-rehost) explains the
compatible-name and type requirements.

Fetch and check from the directory containing `invoice.pkg.kio`:

```sh
kio dep fetch
kio check
kio test
```

<!-- markdownlint-disable-next-line MD033 -->
<a id="the-macro-library"></a>

## The macro library

To use [these macros](../../test-data/poc/macros/) in your own package,
[create `macros.dep.kio` and run `kio dep fetch`](#the-minimal-dependency-workflow)
from the package root. Then import just the modules you need.

- `spine_macros` supplies the everyday `fit`, `reorder_*`, `narrow_*`,
  `widen_*`, `flatten_*`, and `one_*` product/sum adapters.
- `row_macros` supplies `record` / `record_`, `with` / `with_`, and `select`
  for ordinary product slots. The [row-typed record guide](products.md) combines
  these operations with nominal fields and open product tails.
- `tuple_macros` supplies tuple operations such as `head`, `tail`,
  `concat`, `flatten`, `group`, `zip`, and `map`.
- `match` supplies exhaustive, first-match structural dispatch through
  `match`.
- `types` declares the host Boolean type used by the conditional macros.
- `control` supplies lazy `if` branches and Boolean
  `and` / `or` macros with `&&` / `||` operator spellings, plus `not`.
- `sequence` supplies `scope` blocks for local statements. Its `Bind` and
  `Sequence` types and `do` blocks let you sequence actions with a bind function.
- `lookup` supplies the advanced conditional cross-sum helpers `lookup` and
  `contains`. They inspect whether an active sum branch contains a requested
  type; they operate on sum branches rather than product slots.
- `derive` composes an explicit set of candidate rules to build one target
  value through `derive`.
- `type_of` reflects a requested type into the library's user-level type
  representation.
- `show` synthesizes a string renderer for supported structural shapes.
- `algebraic_macros` supplies the DNF-level `iso`, `into`, `onto`,
  `align`, `ease`, and `atom` palette.
- `macro_util` contains shared implementation types and folds for
  macro authors rather than an application-facing surface.

For example:

```kio {@imports_check}
import macros/control { macro if }
import macros/lookup { macro contains; macro lookup }
import macros/match { macro match }
import macros/row_macros { macro record; macro record_; macro select; macro with; macro with_ }
import macros/sequence { type Bind; type Sequence; macro do; macro scope }
import macros/spine_macros { macro fit; macro widen_sum }
import macros/types { type Bool }
```

If your package uses `if`, include `macros/types` in the `bridge` block
to let the host supply `Bool`. Importing the macro does not require
exposing the functions in `macros/control`. See the
[conditional example](../tutorials/language.md#conditionals) for a complete block.
The [operator guide](operators.md#delay-an-operand) shows the selective imports
and delayed right operands for `&&` and `||`. Use that same
imported type for conditions and Boolean-producing host functions. If your
package already declares `Bool`, add `rehost macros/types to app/types;`
to `macros.dep.kio`, where `app/types` is the provider module for that type,
and run `kio dep remap macros`. The generated alias keeps both sides at one
exact identity. Matching `role(bool)` alone does not unify distinct host types.
Include the chosen provider in the package bridge. See
[rehosting](pkg.md#rehosting-a-dependencys-host-items-with-rehost).

[Defining macros](macros.md) explains the reflection ABI behind
these modules. [Building and testing macros](macro-authoring.md)
develops complete small implementations and their callers. [The macro
library case study](../poc/macros.md) covers the library's operations, how its
modules fit together, and its laws; the linked source provides implementation
details.

## The optics library

[`optics`](../../test-data/poc/optics/) provides lenses, prisms, and
isomorphisms as pure function pairs. It includes composition, `view`, `set`,
`over`, prism preview/review, product lenses, sum prisms, and structural
isomorphisms. It depends on `macros` for the spine adapters, so consuming its
materialized package also consumes the committed dependency closure.

Follow the [optics setup](../poc/optics.md#adopting-the-library) to fetch
the package under the local name `optics`. Then import its public module.

```kio {@imports_check placeholder={"optics/optics":"optics"}}
import optics/optics { type Lens; fn compose_lens; fn set; fn view }
```

See [The optics library](../poc/optics.md) for the complete executable tour and
its `equiv` laws.

## Case studies, not drop-in libraries

Two POCs teach integration patterns rather than offering a single reusable
module surface:

- [Higher-kinded types](../poc/hkt.md) shows how a `do` block uses the
  bind function from a `Monad` dictionary and how `derive` selects a
  `Functor` dictionary. Use it as a
  design case study; the focused language mechanics are in
  [Higher-kinded types](higher-kinded-types.md).
- [Dynamic loading](../poc/dyn_load_prime.md) demonstrates a host loading and
  contract-matching an emitted Kio' package. It is an end-to-end loader and
  guest scenario, not a general module to import; start with
  [Dynamic loading](dynamic-loading.md).

## Verifying an adopted package

Run the consumer's normal checks after materialization:

```sh
kio check
kio test
```

`kio test` skips dependency-owned `equiv` declarations by default. Add
`--include-deps` when you intentionally want to discharge the full adopted
closure as well.

After a rule change, use [`kio dep remap`](pkg.md#remapping-offline) to
reuse the saved sources offline. Use `kio dep fetch` to refresh a local
dependency or restore a pinned Git dependency. To move the Git pin, run
`kio dep update`. Check and commit the resulting changes.
