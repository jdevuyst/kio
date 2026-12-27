# What a typed module can read

Consider a checked module in one parsed package. The compiler has already
validated the package boundary. The [cache](../../../kio-rs/src/cache/typed.rs)
frames the compiler identity, pipeline, storage path, module bytes and the
ordered dependency records. As elsewhere this assumes faithful encoding,
collision resistance and a trusted writer. The package name on an entry is
diagnostic. The [storage path](../../../kio-rs/src/cache/keys.rs) comes from
the declared module path.

## Which bindings and bodies matter

In [check.rs](../../../kio-rs/src/cmd/check.rs), each ordinary selective
or qualified import contributes its known package target to the graph.
Those are precisely the ordinary ways to reach a different defining
module under the [import rules](../../../specs/language.md#module-system).
The builtin environments come from the compiler. Missing providers still
fail import validation. Each edge carries two distinct questions.

* What do the declarations mean? For each target, take its signature
  records and the same records for every reachable module. A signature
  can contain a local name. Preserve the path and alias together for a
  qualified import and the provider, selector kind, original name or
  grammar and local spelling for each selective import. Swapping the two
  providers of `x` and `y` can leave `x.Token` and both reachable
  paths unchanged. Sorting **whole bindings** preserves that distinction.
  Extending a provider may change the key, but cannot redirect an existing
  binding. Accepted additions to imports have distinct local introductions.
  A client can also copy a bound type variable's spelling into its own
  inferred type. [Binder normalization](../../../kio-rs/src/pass/alpha_normalize.rs)
  chooses a fresh spelling when a type binder shadows another one or
  has the name of a compile-time builtin type. This includes legal
  binders such as `Comptime_bool` and `Comptime_str` even without a
  builtin import. Fresh names avoid all names in the item. Changing
  only a local name can therefore change the client's emitted files.
  For visible signatures the dependency key uses the same freshening
  predicate and includes the defining item's source whenever a binder
  needs a fresh name. [Recursive lowering](../../../kio-rs/src/pass/desugar/mod.rs)
  restores the source type parameters on both exported and scoped
  continuation entries. Private state types can still compete with a
  nested binder for a fresh name. Lowering reserves names across the
  whole module, including deferred bodies outside the recursive group.
  Include the module source once if an importable recursive member has
  type parameters or needs a fresh signature binder. This can invalidate
  a client even when the chosen spelling stays the same.
* Can typing execute the body? Keep full source for each selective
  provider, because a deferred body can call a selected macro. Qualified
  invocation of a macro is forbidden. A local macro can still name a
  qualified implementation or reach a qualified helper. Its module keeps
  every qualified provider. A macro operator can also name a qualified
  implementation, so retain the matching qualifier. From these roots
  follow **all** ordinary edges for full source. Thus a pure helper
  reached through a module that declares no macro still contributes its
  implementation. This relies on all cross-module calls in a macro
  implementation being reached through the checked import environment.

These records have different [labels](../../../kio-rs/src/cache/keys.rs).
Each composition writes a context and the root path and direct fingerprint,
then one framed path and direct fingerprint per other reachable module
in storage order. The graph and direct table come from the same parsed
module set. Every visited path has an entry, so the missing-entry branch
cannot drop an input. Equal frames therefore give equal maps of the
recorded inputs. A new observation during typing must have its own
argument for inclusion. In particular, this reasoning relies on the
signature renderer preserving every relevant declaration field.

## The worklist and its two clients

[The driver](check.rs) extracts `transitive_same_package_deps` from Rust.
It removes only test instrumentation, expands singleton construction to
one insertion, exposes the nonempty stack before a pop and traverses
each borrowed vector by increasing index. The last failed pop on an
empty vector has no effect. Distinct paths are represented by distinct
machine indices. The proof uses Verus's collection contracts, including
the ordering laws for these indices. The traversal only observes key
equality and membership. The iteration order used for serialization is
a separate property of the ordered set.

[Verus](walk.rs.in) defines reachability by membership in every
edge-closed set containing the root. Following one edge preserves this
property. The stack contains only discovered nodes. Every discovered node
off the stack has all its successors discovered. At termination this
makes the visited set closed, which gives the reverse inclusion. Either
the number of undiscovered nodes decreases or the stack shrinks.
Removing the root yields exactly the other reachable paths, even with
self-edges, cycles and shared subgraphs.

* `retained` takes the two maps described above. For any old reachable
  path, equality gives presence and equal bytes on the other side, even
  if the graph changed. Interchanging the arguments gives the converse.
* `forced` starts one edge earlier at a consumer whose cache entry
  missed. The second client of the walk adds the root back. The union
  over misses therefore forces every reachable implementation before
  constructing the immutable typechecking scope. Reusing a helper's
  typed result need not leave its executable body unmaterialized.

The [package tests](../../../kio-rs/tests/package_check_cache_skip.rs)
compare fresh and warm checking after a provider swap and a change in
the deepest of three macro dependencies. They also exercise a caller
miss with all three dependencies cached. The proof controls drop a
queued edge, stop after the first child, leave the root in its own
dependency list and omit the direct record.
