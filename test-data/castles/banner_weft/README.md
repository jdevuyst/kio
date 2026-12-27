# Banner weft

A teleprinter punches two columns of a three-line banner into each
eight-byte frame. Between `[` and `]`, the head moves down the first
column and back up the second. For example, `[BSACIE]` prints `BE` on
the top strip, `SI` in the middle and `AC` at the bottom.

The two ASCII tapes live in `testapi/main.kio`. There is no stdin.
The receiver ignores noise between frames and waits for the closing
bracket before printing either column. The trace gives the zero-based
offset of each opening bracket and the fate of the frame.

- `ok` prints two columns and punches a copy of the frame.
- `short` means the closing bracket arrived before the sixth character.
- `overrun` discards a frame on the seventh payload character.
- `restart` discards an unfinished frame and starts another at the new
  opening bracket.
- `cut` marks an unfinished frame at the end of the tape.

The intact tape prints `BEACON / SIGNAL / ACTIVE`. Four damaged frames
on the second tape leave `BRIDGE / LIGHTS / ONLINE` and a clean copy
with just three frames. The reader accepts tapes up to 64 bytes. It
composes 32 pairs of bursts and stops early when the tape runs out.

The last line compares the entire eight-byte burst report with one-byte
reads and alternating three- and four-byte reads. Replaying the clean
copy in alternating two- and five-byte bursts must consume it completely
and reproduce it byte for byte. All three checks should print `true`.

## What this adds to the corpus

The frame scanner carries a partial column, a completed column or a
frame awaiting its seal across arbitrary burst boundaries. A generic
transport composes bounded reads, and the same scanner drives two
consumers with different state types. One prints and traces a banner.
The other checks the repaired tape. This exercises recovery in a
continuous text stream with no loop or arithmetic on the host boundary.
