# Rehashing a live dictionary

This dictionary grows while callers read, write and delete integer keys.
Every request returns the previous value, if present, and a flag indicating
whether a write or deletion took effect. A conditional replacement also
requires the previous value to match the caller's expectation.

## Workload

The program constructs 249 requests in Kio and takes no stdin. Keys range
from 0 through 63. Values include zero and negative numbers.

- **All holes** inserts and removes one key at each home slot. Searches for
  absent keys must now stop after a full circuit.
- **Wrap** puts six keys in a cluster starting at slot 6 of an eight-slot
  table. It deletes a key near the head and updates one beyond the hole.
  Taking the first hole immediately would duplicate the later key.
- **Cross** traces the first eight migration steps. Key 22 moves just before
  a conditional write. A second writer has stale information. Key 6 changes
  before its turn, and key 46 is deleted and reinstated while its former
  slot still lies ahead of the cursor.
- **Burst** inserts odd keys in strides of eight. One migration finishes
  with enough live keys to start another immediately.
- **Churn** interleaves removal, failed reads, insertion and replacement.
  **Overtake** adds more keys while checking previous writes.
  **Trim** tries twice to remove every third key. **Survey** reads the
  entire key range, including the gaps.

## Migration and checks

Linear probing starts at the key reduced modulo the table width. A search
remembers the first tombstone and continues until a match, an untouched slot
or one complete circuit. Deletion and transfer both leave tombstones.

When at least three quarters of the slots are live and there is no pending
migration, the dictionary doubles its capacity. Each subsequent request
scans one old slot before resolving the key. New keys go in the destination.
An existing key stays in its current table until its slot is scanned.
Migration refuses to overwrite a key already present in the destination.

With an old table of width N, migration takes exactly N requests. At its
start the destination can fit the original keys plus N additions. Each
request consumes one pending slot and adds at most one key. This bounds
migration work per request even for a run of insertions. A probe can still
visit an entire table.

## Reading the transcript

Each phase reports requests, applied changes, hits with a previous value
and the sum of previous values weighted by their one-based request number
within the phase. The migration line gives the ending live count, destination
capacity and pending old slots, then counts scans, moves and tombstones reused
during the phase. The first migration also shows each scanned slot, its
movement and the request that follows.

`longest` counts slots in the longest successful probe seen during a phase.
`wrapped` is the peak number of entries stored below their home index.
Three checks must hold after every request.

- `replies` compares the previous value and applied flag with a separate
  direct-address array.
- `layout` checks both tables together for duplicate keys, unreachable
  entries, values differing from the reference, entries behind the cursor
  and disagreements in the live count.
- `progress` checks the next slot and its transfer, cursor movement, capacity
  changes and the bound `live + pending <= capacity`.

The final survey finds 40 keys in 128 slots with no pending migration.
The weighted sum is 811195.

## What this adds to the corpus

A mutable open-addressed dictionary has to preserve search paths across
two generations of storage. Arrays of tagged slots, nested request and
migration results, and loop-driven probes exercise that transition under
live traffic. The reference store checks the observable results while
a physical scan catches duplicate or stranded entries even if the next
read happens to find the right value.
