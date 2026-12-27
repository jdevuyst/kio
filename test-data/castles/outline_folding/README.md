# Folding a field handbook

A sound recordist opens a field handbook, folds the branches that are
out of the way, and jumps to a take buried under three closed headings.
The browser gives each section a permanent number such as `2.1.1.2` so
the recordist can still reach it from the short table of contents.

## Input

Each section in [input.stdin](input.stdin) occupies three whole ASCII
lines. The first is a decimal level, the second a nonempty title, and the
third a note. The first accepted section starts at level 1. A new section
can descend one level, stay at the same level, or return to any earlier
level. An invalid level or empty title discards the whole record. The next
record continues from the last accepted heading without a gap in numbering.
A partial final record gets a warning.

The line `browse` in place of a level ends the outline and prints the first
table. End of input also completes the outline. Each command occupies one
line, with its argument on the following line when needed.

| Command | Argument | Effect |
| --- | --- | --- |
| `fold` | Section number | Hide all descendants of the section. |
| `expand` | Section number | Open this section, preserving folds below it. |
| `jump` | Section number | Open the ancestors and show the full heading trail and note. |
| `find` | Exact title | List every matching number and note, including hidden sections. |
| `contents` | None | Print the visible headings and the count of sections hidden under each fold. |

Commands and titles are case-sensitive. An unknown command consumes only
its own line. A missing argument or unknown section leaves the outline
unchanged.

## Reading the transcript

Five rejected records leave 15 numbered headings. With just six visible,
`find` still locates all three copies of `Check`. Jumping to `2.1.1` opens
its parents but keeps the two headings below it folded. The jump to
`2.1.1.2` reveals the take. The final table shows 14 headings, with one
hidden under Room tone.

## What this adds to the corpus

The reader builds a forest in one pass using a stack of unfinished headings
and the list library. Closing each heading restores sibling order and
records its descendant count. The browser then uses that same forest in
three ways. The table skips folded subtrees, title searches visit every
section, and a numbered jump rebuilds only the path and sibling prefixes
leading to its destination. Nested folds make the difference visible in
the transcript.
