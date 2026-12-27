# Mail pickup by rank

A sorting desk has 13 bins in a row. Read the letters in bin order,
counting every letter and skipping empty bins. A courier takes every
fifth letter, starting at the left and wrapping around as needed. After
a pickup the next surviving letter counts as one.

The arrivals and corrections are fixed in `testapi/main.kio`. There is no
stdin or random seed. Each `(bin,delta)` changes one bin's stock. A trailing
`!` marks a rejected change. Bin 10 holds only four letters when the desk
tries to remove five, and bins 0 and 14 lie outside the row.

## Reading the transcript

- `rank[0..13]` counts letters through each bin, starting with the empty
  prefix. Equal consecutive counts reveal an empty bin.
- `select` lists the address of each letter in order. Both the bin and
  offset in `bin.offset` start at one. The leading and trailing `-` mark
  rank zero and the rank just past the last letter.
- Corrections bring the total from 14 letters to 12. The first pickup,
  `5=8.2`, takes the second letter in bin 8.
  Each pickup uses the new ranks and offsets. The last takes the only
  remaining letter from bin 4, leaving all prefix counts at zero.

## What this adds to the corpus

A mutable Fenwick tree supports both prefix counts and their inverse.
The tree builds its strides by marking odd multiples of successive powers
of two. To locate a letter it tries those powers in descending order,
skipping whole blocks and carrying the remaining rank into the next step.
The 13-bin row leaves an incomplete block at the right edge. A search can
probe past that edge, so a lazy guard protects the array read. The pickup
loop matches the optional location and feeds each result back into the
next point update.
