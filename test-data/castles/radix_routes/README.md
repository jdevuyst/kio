# Parcel sorting with persistent radix trees

A depot sends a parcel to the chute whose rule matches the longest prefix
of its sorting code. For example, the day plan sends `00123456` to Harbor
under `001234`. A parcel marked `00123` goes to Port under `0012`. Reaching
the fork between Harbor and Pier gives the parcel no new rule.

## Running the sorting desk

`input.stdin` is a sequence of ASCII commands ending at EOF. Write the
command and **each** argument on its own line. A code has one to nine
decimal digits, including significant leading zeros. The token `*` stands
for the empty prefix. Chutes and plans have nonempty names.

| Command | Following lines, in order | Effect |
| --- | --- | --- |
| `send` | code, chute | Add or replace one rule. Use `*` for the default. |
| `drop` | code | Remove just that rule, keeping more specific rules. |
| `close` | code | Remove every rule beginning with this prefix. |
| `parcel` | code | Print the winning prefix and chute, or `unrouted`. |
| `show` | none | Print the compressed tree. |
| `save` | plan | Give the current tree a new name. Names cannot be reused. |
| `load` | plan | Resume editing from a saved tree. All saved trees remain available. |
| `volume` | width, 0 through 9 | Count fixed-width codes reaching each eligible rule. |

The desk reads each code as one string. It puts a leading `1` in front
before converting to an integer. Even `1999999999` fits in a signed
32-bit integer. Removing the marker after extracting digits preserves
all nine zeros in `000000000`. Rendering the digits back checks that the
input spelled exactly that code.

## Reading the transcript

`expected.stdout` shows the edits and the results of the queries. In a
`table` line, start at `*`, concatenate edge labels as you descend
through braces, and read `=chute` as a rule. Siblings appear in order
with distinct initial digits. For example, `00123{4=Harbor, 9=Pier}`
shares five digits. Removing Pier lets Harbor absorb the fork. A node
with its own rule must remain visible even when only one branch survives.

The night shift replaces Harbor with Night-boat and drops the default.
The diversion plan instead starts from the day tree and closes whole
districts, including a prefix ending inside an edge. Reloading each
version checks that these edits stayed local to the active plan.

A volume report counts codes, regardless of which parcels were queried.
For a rule with `r` digits left to fill, the subtree covers `10^r` codes.
Subtract the codes claimed below it to obtain the rule's own share.
Branches too long for the width contribute nothing. Width zero has just
the empty code. The day plan covers all one billion nine-digit codes.
In the separate Bay test, all ten branches claim their three-digit codes
until dropping `426` hands exactly one back to Bay.

## What this adds to the corpus

This case pairs a persistent, path-compressed decimal radix tree with
two different traversals. Parcel lookup carries a fallback down one path.
Volume reporting combines disjoint subtree counts on the way back up.
One higher-order edit handles insertion, deletion and prefix closure,
splitting an edge at the common run and fusing unary paths on return.
Mutually recursive nominal types tie tables to nonempty branches, with
the list library providing digit sequences, sorted siblings and saved
plans. The printed shape checks compression independently of which
chutes win.
