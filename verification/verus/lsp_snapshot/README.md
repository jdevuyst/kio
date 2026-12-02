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
