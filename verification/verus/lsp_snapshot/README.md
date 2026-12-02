# Retained LSP source authority

The strict source check in `ServerState::entry_sources_are_current` rejects
both an analyzed overlay that is no longer the same open URI, canonical path,
version and bytes, and a newly opened analyzed file that was previously read
from disk. Its scheduled-root check also rejects an analysis superseded by a
newer request affecting one of its recorded source paths. Completion metadata,
rename, and block-label authority use this check; ordinary navigation has a
separate, intentionally weaker stale-good route.

`guard.rs` states the two overlay directions for arbitrary finite or infinite
maps of identity atoms. Verus proves the two consequences, the pointwise
agreement of captured and fresh source bytes under a disk-freshness premise,
and equality of an abstract deterministic computation when the full source
domains agree. It also checks the elementary watermark ordering law. The model represents only captured overlays with a canonical path; the
production predicate rejects any captured version missing that path. An open
URI without a canonical path is outside the modeled map. Identity atoms stand
for exact URI, canonical-path and byte equality, not hashes. The proof does **not** establish that the real analysis captured every
semantic dependency, that disk state was unchanged, that the workspace and
package identities match, or that analysis is deterministic. It also does not
establish publication scheduling, caller selection, concurrency, diagnostics,
or that every LSP operation uses this guard.

`prepare_focused.py` extracts the actual focused-result publication predicate,
`document`, `Snapshot::id`, and `OpenDocument::version` from production Rust.
Verus checks the resulting code with modeled scalar URIs/paths and standard
BTreeMap specifications: a closed document, missing focused lifecycle, wrong
path, or older watermark rejects. `Snapshot::covers` remains an external
body in that proof, so version coverage itself is not verified by it. The
watermark-deletion control must fail the intended postcondition. Unique,
monotonic snapshot IDs and lifecycle ownership remain premises.

`prepare_native.py` extracts the production bidirectional source predicate,
its helpers, and snapshot implementation into an ordinary Rust control. The
control enumerates 1,024 two-document scenarios against an independent case
table, including dependency-only edits, same-version different text,
closed/reopened buffers, irrelevant buffers and root watermarks. Two controls
remove one direction each and must fail. This native finite check exercises
real standard maps but is not a proof over all source sets; the Verus overlay
proof is an abstract model, not verification of the production iterators.
`check_sources.py` fences the exact production methods on which this argument
and its caller claims depend: a source change forces review and update of the
model, assumptions, controls and fingerprints. It is a drift alarm, not a
semantic equivalence proof.

The [scheduling argument](scheduling-argument.md) covers the separate question
of conserving live work and retaining a foreground lease through result
delivery. The source-linked Verus checks cover debounce insertion and cancellation,
cancellation eligibility, worker backlog conservation, and exact-ID
registration and retirement. The existing native scheduling controls still
exercise the production comparison of roots, focus and captured editor view.

Use the shared pinned Verus provisioner and set `VERUS` to its executable,
then run `sh verification/verus/lsp_snapshot/check.sh`. `TMPDIR` must name a
writable temporary root. The command checks the proof, mutation controls,
source correspondence fence and native source-derived controls. It requires
Rust and Python in addition to the pinned verifier. The runner's mutation
checks reject a verifier or native assertion failure only when the expected
failure is observed; an unexpected verifier/tool error is not proof evidence.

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
The admitting decision also checks the captured URI versions and canonical
paths. It absorbs demands against foreground work queued, running, or
waiting for main-thread publication. The main thread assigns a publication
watermark only when a request enters the queue, and releases its admission
record when receiving the result. Dropped or canceled work releases its
record without publishing.

`prepare_scheduling.py` extracts both the admission and queue replacement
decisions and compiles them with the actual snapshot comparison and atomic
cancellation token. A native control checks 256 combinations of scope,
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
