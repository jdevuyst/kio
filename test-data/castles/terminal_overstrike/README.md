# Terminal overstrike

An old printing terminal can make a letter bold by striking the same spot
twice. This compositor turns the stream of keystrokes into a proof sheet.
It keeps the ink under the moving print head, even when the head travels
back across a finished line.

## Input

The first line of `input.stdin` gives the paper width in columns, from 1 to
80. Each following line contains one printable ASCII character other than
space, or one of these controls.

| Token | Action |
| --- | --- |
| `BS` | Back up one column, stopping at column zero. |
| `CR` | Return to column zero without clearing the line. |
| `SP` | Move one column right without striking. |
| `TAB` | Advance to the next multiple of four, even when already at a tab stop. |
| `LF` | Print the line, including a blank one, then start a fresh line. |

A strike advances the head one column. The head stops just beyond the last
cell, where further strikes count as clipped. A backspace there returns to
the last cell. The end of input prints a pending line once.

## Reading the proof

Each numbered line shows the final head position and clipped strike count,
followed by the glyphs and a style mark under each cell. Positions start at
zero. Repeating a letter gives `B`. Adding `_` before or after a letter gives
`U`. Doing both gives `*`. An underscore on its own stays visible.

Two different non-underscore glyphs leave a permanent collision. The proof
shows `?` with `!` below it and lists the first conflicting pair beside the
style row. A literal question mark has no collision flag.

The eleven-column fixture prints seven lines. In `Kio PRESS`, the first
three letters demonstrate all three styles. Line 3 clips two strikes before
a backspace recovers the last cell. Line 4 reports `@0=1/0 @8=8/9` in column
order even though the right-hand collision happened first. Line 5 is blank.
The final carriage return leaves bold `DONE` intact at end of input.

## What this adds to the corpus

Two persistent lists from `list/core` form a zipper around the print head.
A backspace transfers one cell between lists. A carriage return transfers
the entire reversed prefix. This lets one stream exercise cursor movement,
overlapping strikes and ordered rendering without host arrays or string
slicing. The `rec(loop)` walks use `match` on list cells and optional strikes,
and row updates keep the cursor and clipping count together.
