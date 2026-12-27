# Guillotine stock cutting

A shop buys one rectangular sheet per order. How much can it earn by
cutting the sheet into standard parts? The saw must travel all the way
across the current rectangle. Every cut removes a strip as wide as the
blade (the kerf) and must leave two positive rectangles. A whole rectangle
can become one exact catalog part or an offcut worth nothing. Demand for
each part is unlimited.

## Input

`input.stdin` gives one ASCII field per line. It starts with a template
count from 1 to 64. Each template takes five lines in order.

1. A unique part code. Use one printable character for a one-column map
   symbol. The codes `.` and `#` are reserved.
2. Width in whole units.
3. Height in whole units.
4. Unit price from 1 to 100000.
5. Either `fixed` to preserve grain direction or `turn` to permit a quarter turn.

Orders follow until EOF. Each takes four lines giving the sheet name,
width, height and kerf. All dimensions range from 1 to 32 and kerf ranges
from 0 to 32. Orders share the catalog and use fresh stock.

## Reading the plans

The solver maximizes sales value, then finished area, then minimizes the
number of cuts. It keeps the first remaining tie. It considers templates in
input order, vertical rips in increasing distance from the left, then
horizontal crosscuts in increasing distance from the top.

Each order starts with its sheet dimensions and kerf. Instructions give
the top-left corner and dimensions of the rectangle being processed.
Coordinates start at zero on the original sheet. A rip at `x` consumes
columns starting at `x`. A crosscut at `y` consumes rows starting at `y`.
Follow the left or upper child first. The map shows the finished parts by
code, `#` for material lost to the blade, and `.` for intact offcuts.

The summary reports value, piece and cut counts, and the areas of all
three destinations. Yield is the share of the sheet sold as parts,
truncated to tenths of a percent. A `verified` line means that replay
reconstructed the original sheet, checked every part against its
template, accounted for every square unit and reproduced the solver's
score.

Compare Oak and Veneer in `expected.stdout`. On the same 9 by 7 sheet,
a one-unit kerf leaves four parts worth 77. Zero kerf allows seven parts
worth 104. On Birch, one F and two Cs beat two Bs on finished area, 20
to 16, at the same value of 28. Trim favors one F over two As because it
requires no cut. Handle turns A, while Inlay must leave the whole sheet
unused because B has a fixed orientation.

## What this adds to the corpus

The dynamic program searches two dimensions using the list library.
At each rectangle it pairs shorter spans from opposite ends of the
current row and column after removing the kerf allowance. Each winning
entry retains a recursive cut pattern. A second traversal expands shared
patterns into separate physical coordinates. A right fold then joins
the pieces back together, checking alignment and blade clearance at
each joint. This tests a persistent table, recursive nominal sums,
continuation calls and row updates together, with the cut sequence and
a cell-by-cell drawing as observable results.
