# What an enriched module can read

The cache stores the result of recovering structure from a checked Kio′
module, then optimizing it. A provider can change without changing the
consumer's source. In particular, changing the purity of an imported
function can change which calls must be retained.

## The key and the two readers

[Enrichment.lean](Enrichment.lean) treats the maps as ordered lists of
entries. Paths are byte sequences. A key in either nominal table is
ordered first by the consuming module, then by the visible head. The
empty head sorts first. Therefore Rust's range from `(path, [])`
inclusive to `(path + NUL, [])` exclusive uses exactly the path
predicate in `selected`. The theorem `interval` shows that the predicate
means equality. Even the path ending at the upper bound is excluded.
The theorem permits arbitrary bytes, including zero.

[PackageKeyInputs](../../../kio-rs/src/cache/enriched.rs) builds both
nominal tables in the same traversal of resolved member heads. Only
ordinary projectors return a payload directly. The shared traversal omits
existential projectors from both tables and both direct passes. A change
to this distinction changes table membership at each affected head.
The key saves the defining module and declaration even when the consumer
has renamed them. [PureFunctions](../../../kio-rs/src/pass/purity.rs) records each
module's pure local definitions, selective imports under their local
name, and qualified members under the alias and member name. These are
the facts after resolution. The proof treats each fact as an opaque
value so that equality includes the entire value, even for an imported
function in a nested map.

The key path restricts the two tables separately and retrieves the
purity map for the consumer. The two passes instead receive the whole
catalogue. The independent definition `reads` follows their lookups.

- [Recovery](../../../kio-rs/src/pass/structural_recovery.rs) takes the
  consumer's purity map or the empty default. For each of its fields it
  gets the member at the exact scoped name. It skips a missing member,
  checks that the two identities agree, and uses the visible head, FFI
  key and projector. Theorem `joined` preserves both present and missing
  lookups. Recovery copies the module path, so the next pass uses the
  same consumer.
- [Optimization](../../../kio-rs/src/pass/optimize.rs) takes the same
  purity map or its default. It reads each matching member's visible
  head, owner, constructor and projector, even in the absence of a field.
  Removing a shadowed head within a body depends only on that context
  and the module. Neither pass receives the original package after
  building its context.

Theorem `complete` recovers these inputs from the projection, preserving
order even for unequal table domains. Theorem `reuse` lifts equality
through the two passes, for any deterministic functions of those inputs.
The actual key serializes the typed module and the three maps with
separate lengths. The conclusion assumes faithful serialization, no
digest collision, a matching compiler and a trusted cache writer. It
does not establish the correctness of the purity analysis itself.

## Checking correspondence

[The comparison](../native/solver.rs) compiles the actual `scoped_to`
method with standard ordered maps and distinct row numbers as values.
It checks both row identities and key retention. It varies all three
tables across 256 masks and eight consumer paths, including prefixes,
descendants, a multibyte character and the exclusive upper bound. It
includes empty, bare and qualified heads.

The Rust test `imported_purity_is_keyed_and_survives_every_enrichment_path`
compares direct, disabled, cold and warm results, changes only provider
purity and checks that the consumer changes on reuse. The recursive
newtype and qualified-head tests in the same module exercise real inputs
to both readers.
