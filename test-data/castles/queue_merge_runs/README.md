# Stable natural merge sort

The program tags each key with its zero-based input position, then discovers
runs by scanning for a strict decrease. Each bracketed group in the scan is
one maximal nondecreasing run. The four inputs are built in Kio and use no
stdin.

Each pass takes adjacent pairs from a FIFO queue and merges them into a
fresh queue of runs. Equal keys come from the left first. When a pass has
an odd number of runs, the last one goes to the back of the next queue
unchanged. The transcript counts comparisons between the two live heads.
Appending the remaining suffix needs no comparisons.

The mixed input goes from five runs to three, two and finally one. The
last run waits through two passes. In the final row, the five entries with
key 3 appear as `3@0 3@1 3@10 3@14 3@15`. Descending input starts with
six singleton runs. The all-equal and empty inputs need no merges.

After sorting, `stable` checks that keys are in order and that positions
increase strictly within each group of equal keys. To check `conserved`,
the program removes one matching key and position from the result for
every input entry. It must find every pair and have nothing left over.

## What this adds to the corpus

A queue of lists schedules complete merge passes. A second use of the
queue builds individual runs and hands them back as lists. This combines
the queue library with its own list dependency, a variadic literal that
assigns positions in input order, and a separate check for lost or
duplicated entries. The queue host adapter shares the runner's integer,
addition and iteration capabilities.
