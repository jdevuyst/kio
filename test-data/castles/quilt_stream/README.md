# Quilt strip proof

A patchwork editor wants to see which fabrics will touch when a strip
folds back on itself. Read each row of the proof across the crease
`||`. The first row is nearest the fold, the last nearest the loose
ends. Brackets enclose one patch. A dash outside brackets means the
other half has run out.

## Reading the pattern

Each ASCII line in `input.stdin` names a patch. Spaces count, and a blank
line makes an empty patch `[]`. Only the following whole lines have a
special meaning.

- `---` alternates between a fold and a cut. A fold starts the second
  half. A cut ends the strip and resets the ink for the next one.
- `*` and `~` open ink styles that frame each subsequent label, even
  across a fold. They nest. A slash `/` closes the innermost style
  or prints as a patch if no style is open.
- A backslash `\` quotes the next line as a patch, including a separator
  or another backslash. If the input ends here the backslash itself
  becomes a patch.

End of input finishes the current strip. Without a fold, the entire
strip forms the left half. A fold alone starts a numbered strip, even
when both halves are empty.

## Expected proof

The fixture prints five strips with 3, 4, 2, 3 and 2 rows. In the first
strip the last patch before the fold, `gold star`, meets `blue star` in
both inks. The second strip pairs an empty label with a literal star
before the right half runs out. The third has an empty left half. The
fourth starts in plain ink and ends with an unpaired charcoal patch.
The fifth ends on a quote with no fold, so the literal backslash appears
above the remnant, both in the same ink.

## What this adds to the corpus

This typesetter reverses one column while reading the other in order.
Each `recur(cont)` in `fold` saves one rendered label. As those calls
return, each takes one patch from the second half or leaves the cut or
end marker in place for the next missing patch. The reader carries a
chain of drawing functions and their enclosing ink scopes independently
of the fold. This combines nested text styles, ragged alignment and
incremental output using only whole-line input, equality and concatenation
for text processing.
