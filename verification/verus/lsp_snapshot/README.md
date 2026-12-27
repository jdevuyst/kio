# Retained LSP source authority

The strict source check in `ServerState::entry_sources_are_current` rejects
both an analyzed overlay that is no longer the same open URI, package path,
resolved target, version and bytes, and a newly opened analyzed file that was previously read
from disk. Its scheduled-root check also rejects an analysis superseded by a
newer request affecting one of its recorded source paths. An enclosing package
cannot supersede a separately declared package. A loose tree has no such
boundary. Completion metadata,
rename, and block-label authority use this check; ordinary navigation has a
separate, intentionally weaker stale-good route.

`guard.rs` states the two overlay directions for finite
maps of identity atoms. Verus proves the two consequences, the pointwise
agreement of captured and fresh source bytes under a disk-freshness premise,
and equality of an abstract deterministic computation when the full source
domains agree. It also checks the elementary watermark ordering law. The model represents only captured overlays with a canonical path; the
production predicate rejects any captured version missing that path. An open
URI without a canonical path is outside the modeled map. Identity atoms stand
for exact URI, package path, target and byte equality. A link to a different
target changes the identity even if both files contain the same bytes. The proof does **not** establish that the real analysis captured every
semantic dependency, that disk state was unchanged, that the workspace and
package identities match, or that analysis is deterministic. It also does not
establish publication scheduling, caller selection, concurrency, diagnostics,
or that every LSP operation uses this guard.

`check.rs` extracts the actual focused-result publication predicate,
`document`, `Snapshot::id`, and `OpenDocument::version` from production Rust.
Verus checks this code with scalar URI and path identities. It requires
well-formed `BTreeMap` values for documents and focused analyses. Production
uses the standard map operations with owned URI keys whose ordering stays
fixed while stored. The guard rejects a closed document, a missing focused
lifecycle, a wrong path or an older watermark. `Snapshot::covers` remains an external
body in that proof, so version coverage itself is not verified by it. The
watermark-deletion control must fail the intended postcondition. Unique,
monotonic snapshot IDs and lifecycle ownership remain premises.

`controls.rs` extracts the production bidirectional source predicate,
its helpers, and snapshot implementation into an ordinary Rust control. The
control enumerates 4,000 two-document scenarios against an independent case
table, including dependency-only edits, same-version different text,
retargeted links, closed/reopened buffers, irrelevant buffers and root watermarks.
The native harness supplies a package with or without a manifest. It uses
the production code to derive its root. Removing either direction of the
source check or ignoring the manifest boundary must fail the control. This native finite check exercises
real standard maps but is not a proof over all source sets; the Verus overlay
proof is an abstract model, not verification of the production iterators.
`check.rs` fences the exact production methods on which this argument
and its caller claims depend: a source change forces review and update of the
model, assumptions, controls and fingerprints. It is a drift alarm, not a
semantic equivalence proof.

The [scheduling argument](scheduling-argument.md) covers the separate question
of conserving live work and retaining a foreground lease through result
delivery. The source-linked Verus checks cover debounce insertion and cancellation,
cancellation eligibility, worker backlog conservation, and exact-ID
registration and retirement. The existing native scheduling controls still
exercise the production comparison of roots, focus and captured editor view.

## Whole-package rename

A file with no reference in the saved index can acquire one while a user
is editing another file. Checking only the files in the proposed edits
would miss that new reference.

Both Prepare Rename and Rename call [`rename_analysis_for_file`](../../../kio-rs/src/lsp/state.rs).
After the overlay check, the server uses the [same file discovery](../../../kio-rs/src/package_collection.rs)
as full package analysis. Every disk entry must occur in the stored source
map. Directory traversal lists each path once, so equal counts imply equal
domains. A closed source must match byte for byte. Open text comes from
the editor, even if its disk copy differs. A source link keeps its package
name for lookup. Rename requires one package path per target and rejects
a second buffer opened through a different path. If any check fails, the server
withholds the answer and schedules analysis. The [rename handler](../../../kio-rs/src/lsp/mod.rs)
also rechecks closed edit targets before returning them.

The source guard follows `walk_with_overlay` through `walk_inputs` to
`parse_package_sources`. A complete editor overlay supplies the file list.
Otherwise the walk sorts the disk inventory before reading the files.
For a declared package both walks take module names from `src/` and the
declared dependencies in `deps/remapped/`. They retain root metadata
and stop at nested packages. Neither the original copies nor modules
outside those trees belong to the checked set. The disk walk also supplies
the inventory for rename.
The editor passes no saved-file session. The choice of parser for other
callers comes after this inventory decision.

`rename_sees_fresh_inputs` proves that these tests imply equality of the
entire input map and therefore agreement for any deterministic query on
that map. `check.rs` removes the size and byte checks separately.
Both changes break the proof. The [protocol tests](../../../kio-rs/tests/lsp_smoke/binding_edits.rs)
compare the retained result with a second server after an existing file
acquires a use, a new importer appears, or a closed provider changes.
The first two scenarios exercise the case where the original targets
still match.

The proof assumes the same package root, a stable filesystem during the
read, unique paths, deterministic non-source inputs and a complete package
walk. It cannot prevent a concurrent writer after the check. The extra
read is specific to whole-package rename and its preparation. The general
overlay theorem still requires disk freshness from its callers.

## Reproduction

Run `sh verification/verus/check.sh lsp_snapshot` from the repository root
with [the pinned tools](../../README.md). The Rust driver checks the proof,
the correspondence with production source and the native controls.
Each mutation must trigger the expected proof or assertion failure.

For retained LSP work, separately establish dependency-closure completeness,
external disk-change detection, fresh-versus-retained behavior through real
editor requests, same-version close/reopen, publication interleavings, and the
correct authority boundary for every consumer. Those checks belong to the LSP
performance and correctness work; this proof does not authorize stale edits or
claim whole-server equivalence.

## Scheduling equivalent work

The worker can absorb a repeated foreground demand while a live request
covers the same package and focus. A focus includes the stable editor URI
and canonical file path. The captured editor revision changes on open,
edit, save and close, including when a client reuses a document version.
The admitting decision also checks the captured URI versions, package paths
and link targets. It absorbs demands against foreground work queued, running, or
waiting for main-thread publication. The main thread assigns a publication
watermark only when a request enters the queue, and releases its admission
record when receiving the result. Dropped or canceled work releases its
record without publishing.

`controls.rs` extracts both the admission and queue replacement
decisions and compiles them with the actual snapshot comparison and atomic
cancellation token. A native control checks 512 combinations of scope,
focus, version, path, revision and lease state. Five mutations remove the
guards for root separation, focus separation, revision changes, canceled
work and cross-root replacement; each must produce a disagreement. The
adapter uses integer URI identities and real Rust paths and maps. These
controls cover the production decisions at a finite bound. They do not prove
canonicalization, complete filesystem observation, channel delivery or
liveness. Current source and publication authority still determine which
typed observations or edits the server may return.

Full diagnostics have one debounce intent per package. A stable package's
latest work survives edits and foreground takeover in other packages.
Eventual publication assumes the worker and main loop are serviced and that
the package stops changing long enough to finish analysis. A newer
overlapping root can indicate filesystem topology has changed. Publication
checks the recorded lexical source paths and current ownership before
discarding affected output. A surviving parent root may be rescheduled.
An accepted clean analysis can clear a prior diagnostic of the old owner
once it authenticates the exact current source. These latter checks have
editor-protocol controls, and remain conditioned on observed scheduling
and the source information a result carries.
