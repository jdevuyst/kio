# Junction outages

A water utility wants to know which sites can still supply one another
while a junction is closed. Closing a site takes every incident pipe out
of service. Water can travel either way along an open pipe.

[The district and requests](workdir/src/testapi/main.kio) are built in. There
is no stdin. Sites are numbered 0 through 15. Each pair of distinct sites
appended to the pipe array defines one pipe, numbered from zero in insertion
order. Pipes 9 and 10 both connect 6 to 7. Sites 11 through 13 form a
separate network, and site 14 stands alone. Each request gives a source,
a destination and one site to close. The next request starts with the
whole district open again.

## Reading the report

The first nine block entries group pipes by where water can detour around
a failed site. A bridge forms its own block, and an isolated site gets a
block with no pipes. Block IDs follow completion order. The pipe list shows
the order in which pipes left the traversal stack, with sites in order of
first encounter on that list.

Five sites belong to multiple blocks. For each, the report counts the
branches left by its closure and the unordered pairs of surviving sites
that lose service. Closing site 4 has the largest impact. Its three branches
contain six, four and one site, so 6 × 4 + 6 × 1 + 4 × 1 = 34 pairs lose
service.

The final requests show either an ordered list of pipes, the blocks on
the two sides of the cut, two originally separate network roots, or an
offline endpoint. Compare the first two deliveries from 0 to 8. Closing
3 sends water through 5, and closing 5 sends it through 3. An empty route
means the water is already at the requested site.

## What this adds to the corpus

An iterative low-link traversal keeps unfinished visits and unassigned
pipes on separate stacks. Tracking the incoming pipe by ID preserves the
second edge of a parallel pair. The resulting block-cut forest retains
ordinary sites as leaves. Each request climbs parent links to find a
common ancestor, then either names the severed branches or searches
backwards within each block to assemble a physical route.

The program checks all 136 unordered site pairs, including self-pairs,
under each of 16 closures. An independent flood over the original pipe
list labels connected components before and after each outage. It checks
which branch contains each endpoint, verifies network roots and walks
successful routes pipe by pipe. The expected result is 2,176 checks with
zero errors. This couples a reusable graph index to constructive routing
and exhaustive verification, using nested mutable arrays, nominal rows,
sum-valued answers and loop-driven traversal across modules.
