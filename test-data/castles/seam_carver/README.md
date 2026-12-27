# Seam carver

A tiny face sits in a 9×7 grayscale portrait. The carver removes one winding
strip of pixels at a time while preserving the face. The digits and mask in
`workdir/portrait.kio` are the complete input. The `testapi-array` runner
needs no stdin.

A vertical seam visits one pixel per row from top to bottom. Each step can
stay in the same column or move one column either way. A horizontal seam
follows the same rule from left to right. The energy of a pixel is the
absolute difference between its left and right neighbors plus the absolute
difference between its upper and lower neighbors. At an edge, the pixel
itself stands in for a missing neighbor.

Each line of the trace gives the minimum total energy and, in brackets,
the number of seams attaining it. Ties within an axis pick the
lexicographically smallest sequence of indices. After `cut V` the indices
are columns, and after `cut H` they are rows. The pairs after the arrow
identify those same pixels in the original portrait. All coordinates
start at zero in the top left.

The unmasked preview crosses the face and leaves the image unchanged.
During carving, a seam that touches any starred pixel is forbidden. Each
pass compares the two best legal seams by energy per removed pixel and
chooses vertical on a tie. The first horizontal seam wins because 27 over
nine pixels is cheaper per pixel than 23 over seven. The carver recomputes
both optima after every cut. At 4×4 both cost 33 and it cuts vertically.
One more horizontal cut leaves just the protected 3×3 face.

## What this adds to the corpus

This case combines dynamic programming with repeated changes to the pixel
grid. A row of scores carries shared recursive paths to the opposite edge.
The solver merges tie counts as it moves up the raster, then traces the
winner into an array of indices. Transposing the raster lets the same solver
handle both axes while the original coordinates travel with each pixel.
