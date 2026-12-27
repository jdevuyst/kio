# Subtitle cues

A subtitle editor retimes a train journey one cue at a time. It holds one
cue until the next valid cue reveals whether their display times overlap.

## Input

Each command and each of its fields occupies one ASCII line in
`input.stdin`. Times are decimal milliseconds.

- `shift` takes one signed offset between -86400000 and 86400000. It
  replaces the previous offset for subsequent cues. The initial offset is
  zero. A cue already waiting for display keeps its assigned times.
- `cue` takes a start time, an end time and a nonempty caption. The
  source interval must satisfy `0 <= start < end <= 86400000`.

The reader consumes the whole record before validating it. For example,
the broken timestamp `oops` belongs to a cue whose caption is the word
`shift`. That caption cannot change the offset. An unknown command consumes
one line. A truncated final record counts as one error.

## Output

Offset changes and skips appear immediately. Numbered lines give the final
display intervals and captions. The editor clips starts at zero, drops
cues ending at or before zero and rejects starts at or before the waiting
cue's start. Each later start closes the waiting cue at the earlier of
its scheduled end and that new start. The first cue loses 550 ms to the
second. Touching intervals need no trim.

EOF releases the last waiting cue, even after a truncated record. The
summary counts displayed cues and rejected records. Its duration adds up
the final display intervals, excluding silent gaps.

## What this adds to the corpus

The editor combines recovery from malformed records with one-cue lookahead.
A single match on two optional timestamps and a caption calls a validator
that takes the caption first. The recursive reader carries an opaque track
whose row updates keep the pending cue and running totals together. The
fixture tests that a bad record cannot flush the queue and that changing
the offset between cues can produce an exact join.
