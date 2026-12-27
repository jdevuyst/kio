# Arena blocks

A client issues the same 25 allocation, resize and release requests to
two 30-word arenas. The first uses first fit, the second best fit. The
requests are in `testapi/main.kio`. The program reads no input.

## Why placement matters

After the client releases handles 2 and 4, the holes hold nine and five
words. Handle 6 needs four. First fit takes the front of the nine-word
hole, leaving two holes of five words each. Best fit takes the front of
the five-word hole, saving the larger run. Both arenas have ten words
free when handle 7 asks for eight, but only best fit can grant it.

The same choice affects resizing. Handle 3 grows in place under first
fit and moves to a lower address under best fit. Later, handle 6 moves
to a higher address under first fit and grows in place under best fit.

## Reading the trace

Each request names a handle, followed by the requested length for
`new` and `size`. Addresses start at `@0`. The result comes first,
then the audit, total free words, largest hole and memory map in
address order. For example,

```text
new 7 8 -> denied | ok free=10 largest=5 | 1*4 6*4 .5 3*4 .5 5*8
```

Here `6*4` is handle 6 occupying four words and `.5` is a five-word
hole. An occupied handle is `busy`, and releasing an unused handle
reports `absent`. Zero-length requests and requests that cannot fit
are refused. A failed resize reports `kept` with the original address.
Both traces end with one free run of 30 words.

## How the checks work

The allocator keeps a separate array of boundary tags. Each block's
first and last entries contain its length, positive for an allocation
and negative for a hole. Interior entries are zero. Even a one-word
block fits this scheme. The forward search scores fitting holes by
their unused space. First fit scores every choice zero, best fit uses
the spare word count, and the first minimum wins. A zero score ends
the search immediately.

Releasing a block reads the neighboring tags and joins adjacent holes
on either side. A resize can split off a tail or absorb free space to
the right. If that fails, it must reserve a new block before copying
the payload and releasing the old one. The client writes a pattern
derived from the handle and offset only into newly acquired words.

After each request, a second traversal works backward from the last
word. It verifies the tags, checks for adjacent holes, matches every
live span to a handle and checks the total number of handles. It also
checks every payload word, including preserved prefixes after a move
and cleared words in free spans. Four probes on copies of a smaller
arena damage a header, lose a word, duplicate a handle and split a
hole. The audit must catch all four and still accept the original.

## What this adds to the corpus

This case compares two placement policies on a fixed arena with
explicit releases and persistent fragmentation. The compacting garbage
collector exercises reachability and relocation of all survivors.
Here a function stored alongside the mutable arrays determines where
one request lands, and optional address-length pairs let the client
verify that unrelated allocations stay intact across local changes.
