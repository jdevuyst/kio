# At the tide line

An editor is revising a pocket guide to the coast. A page reference in the
manuscript names a stable leaf such as `@17`. Readers need the printed page
number, which changes as the editor inserts, cuts and moves leaves. This
program prints a concordance between the original edition A and revision B.

## Inputs

[The manuscript](workdir/src/shore.kio) supplies ten leaves, their subject marks,
links to other leaves, a subject vocabulary and nine amendments. It reads no
stdin. Subject IDs also give the printing order for the index. Repeated marks
on one leaf count once.

An insertion or move specifies the one-based page the leaf should occupy
immediately after that edit. Cutting a leaf removes its marks. The program
rejects duplicate leaf IDs, missing leaves and destinations outside the
book, keeping the last accepted edition intact.

## Reading the proofs

Five amendments take effect and four fail. Both proofs print after the edits.
Each page lists its subjects and the destinations of its links. The final
lookup in each proof asks for the page just past the end. The colophon has
an empty subject list, while an absent page prints `missing`.

- The reference from Salt pans to `@99` starts unresolved and becomes page 2.
  The cut of Bell Rock leaves two broken links in B. Each proof checks that
  leaves round-trip through their page numbers and that the subject index
  agrees with the marks in both directions.
- The subject index merges consecutive pages. Tide changes from `[2-5, 9]`
  to `[2-7, 10]`. Fog gains its first page and Wreck loses its last.
- The see references follow chains such as Sandbar to Bar to Shoal.
  Cove and Inlet point back to each other. Flats points to an unknown ID.
- The final table pairs page numbers for every leaf from either edition.
  Nine leaves survive, one disappears and two are new.

## What this adds to the corpus

This publishing workflow separates persistent subject membership from changing
page order. It combines the `list` library's edit sequence and page order with
the `dict` library's index of lists. Moving a leaf preserves that index.
A separate pagination pass translates the hits and folds them in numeric order
into page ranges. The two editions remain available together for cross-reference
resolution, dictionary union and intersection, and reverse lookups.
