# Scheduled work and foreground leases

Preserving a diagnostic request is a scheduling safety property. After a
transition for one package, an unrelated package's full-analysis request
should remain pending, runnable, or already delivered. A newer request in
the same package can supersede earlier work in its own scope. Completion,
including a canceled analysis with no result, disposes of a lease by exact
snapshot ID. This is separate from checking whether an analysis may publish
its diagnostics or authorize an editor action. [Retained source authority](README.md)

## Why the transitions preserve work

- The debounce queue keeps one `(request, deadline)` per package root.
  `Pending` writes that root's entry. `CancelOlderOrEqual` looks up and
  removes that same root only if its ID is at or below the supplied cutoff.
  On a deadline the worker receives the exact entry removed from the map.
  A different root keeps its own deadline. A same-root post relies on the
  single main-thread sender and its monotonically allocated IDs.
- The cancellation registry orders requests by snapshot ID. A new full
  request cancels recorded older work for its root. A focused request
  preserves full work and cancels older work only for the same root and
  focus. Removing an ID after successful consumption, cancellation, or
  failed send does not alter any other ID. A cancellation flag is specific
  to one request and shared between that entry and its worker copy.
- The worker compares the package root and optional focus before discarding
  a request. Within a substitutable scope the greater ID survives and the
  discarded ID loses its registry entry. Between different scopes, the
  worker retains both requests. It keeps either the old or the foreground
  request current and appends the other to the existing backlog. The
  unrelated request retains its identity and payload.
- Registering an equivalent foreground request is suppressed only after an
  observed match in the registry. The entry must have a live cancellation
  flag, equal root and optional focus, and the same recorded editor view.
  That view includes a present editor revision, overlay versions and
  canonical paths. Closing and reopening with the same version changes the
  revision. A different root, focus or editor view is eligible for a new
  request. The main thread advances its scheduling watermark only when a
  new request entered the work channel. These comparisons describe a
  scheduling decision at the observation, since a worker can cancel the old
  entry afterward as part of replacing it with newer work.
- When the analysis yields a result that is successfully sent, the worker
  leaves that ID registered. The lease therefore covers the interval after
  computation and before the main loop consumes the result. A repeated
  request can use the completed pending result without restarting analysis.
  A failed send or no result retires the ID. The main loop and its final
  receive path each retire the ID they received before publishing. There is
  no interposed client dispatch during that retirement and publication.
  A legitimate cancellation or supersession can remove the same lease
  sooner. This does not imply the old result will still be accepted.

[Production scheduler](../../../kio-rs/src/lsp/worker.rs) · [Editor view and ID](../../../kio-rs/src/lsp/snapshot.rs) · [Main-loop work and receive](../../../kio-rs/src/lsp/mod.rs)

The argument assumes unique nonwrapping IDs, valid queue ownership, the
serialized main-thread dispatcher, and successful transfers when describing
runnable or delivered work. Equality of captured editor views relies on an
editor revision change for every relevant overlay or lifecycle change.
Relevant disk changes without an editor signal can still invalidate a view.
Freshness checks and native protocol tests address those separate questions.
Progress also needs eventual service, finite competing activity, and a
worker that returns. The argument does not bound latency, prove atomic or
channel implementations, or require results after `Stop`.

## Production-linked check

`prepare_scheduling_proof.py` reads the live branches of `worker.rs` and checks
both result consumers in `mod.rs`. Its projection uses value IDs for exact
roots and focuses, logical maps for the locked registry and per-root debounce
map, and a sequence for the worker backlog. Removing a registry ID uses map
removal. Appending a request keeps the entire existing backlog as its prefix.
The send outcome and the observed `entries.values().any(...)` comparison are
inputs to the projected transition. The existing finite scheduling controls
exercise the actual foreground comparison and editor-view predicate. The
proof relies on that observed comparison and checks the admission decision
and insertion or non-insertion that follow it. The two cancellation loops
inspect a locked map and remove the collected IDs. Verus checks the actual
eligibility predicates; the loop-to-map argument is the first two points
above. Source fences tie the claims to the cancellation message's request
root and ID, focused preserving mode, the watermark update after admission,
and the forwarding of the exact request removed at a deadline.
[Extraction and source fences](prepare_scheduling_proof.py)

The contracts range over arbitrary pending maps, retained leases and worker
backlogs. Two independent scopes preserve both work items and every prior
queued request. Suppressed admission leaves the map unchanged. Successful
send preserves the map until the matching receive transition, while canceled
or unsent work retires its own ID. The composed lease proof assumes a live
matching observation between those transitions and excludes intervening
supersession. The controls make the check reject early retirement, a leaked
canceled lease, receipt of the wrong ID, dropping a deferred root, canceling
a foreign root, losing independent pending work and registering a suppressed
request. [Theorems](scheduling-proof.rs)
