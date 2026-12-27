# Signed tableaux for propositional sequents

Can `p1 | p2` force `p3`? The first proof gives each alternative a way
to imply `p3`. The second removes the implication from `p2`. Both searches
close the branches that assume `p1`, but the second finds a counterexample
when only `p2` is true.

The program reads no stdin. [The entry point](workdir/src/testapi/main.kio)
builds seven sequents. A sequent is valid if every assignment
that makes all premises before `|-` true also makes at least one conclusion
after it true. An empty left side puts no restrictions on the atoms. The
connectives are negation (`~`), conjunction (`&`), disjunction (`|`) and
implication (`->`).

## Reading the proof

To refute an inference, the tableau requires each premise to be true
(`+`) and each conclusion false (`-`). The root is `*`. A line with
`gives` adds requirements to the same branch. A split creates two
branches, marked `L` and `R`. Each inherits the pending formulas and
atomic assignments from before the split.

A clash between opposite signs of one atom closes a branch. A valid
sequent exhausts the agenda. The four proofs close 5, 2, 2 and 2 leaves
respectively, including a proof with two conclusions and a proof of
Peirce's law with no premises.

A branch with no remaining formulas supplies a countermodel. The program
sets unspecified atoms to false and evaluates the original formulas under
that assignment before printing `INVALID`. The three countermodels show
the missing implication, an unjustified conjunction, and an implication
with a true antecedent and a false consequent.

## What this adds to the corpus

This search branches on the structure and sign of a formula. An explicit
depth-first agenda preserves sibling states while a `rec(loop)` traversal
pursues each alternative. The proof records the expansion and clash at
each path. A separate recursive evaluator checks open leaves through a
valuation function. The two traversals combine recursive nominal sums,
imported `match`, `widen_sum` and `if` macros, and a host loop.
