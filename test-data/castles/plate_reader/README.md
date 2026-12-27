# Plate reader

A photo archive keeps a glass negative and its paper print together. The
negative's label gives the scene first. A clerk looking for a print starts
at the drawer, so the print label lists the same four fields in reverse.

| Medium | Six columns, left to right | Example |
| --- | --- | --- |
| Glass negative | `G`, site, light, `-`, drawer, sleeve | `GHD-1a` |
| Paper print | `P`, sleeve, drawer, `/`, light, site | `Pa1/DH` |

Sites are harbour (`H`) and ridge (`R`). Light is day (`D`) or night (`N`).
Each drawer (`1` or `2`) has a front sleeve (`a`) and a back sleeve (`b`).

The scans live in `workdir/testapi/main.kio`. The program reads no stdin.
Each line of output starts with the original scan in brackets. The first
two scans both locate the harbour by day in the front sleeve of drawer 1.
For a damaged plate the clerk reports the first unexpected character or
the field cut short. Anything left after six valid columns appears as an
unexpected suffix. The last scan succeeds after a run of damaged labels.

## What this adds to the corpus

The medium parser returns another parser. Each pair of field parsers
works in both reading orders and returns the same typed product in either
order. The archive uses the macro library's `do` with its own `bind` to
thread the unread text through these parsers and stop at the first error.
The cases include every possible short length, so even a missing first
character exercises the bounds check before slicing.
