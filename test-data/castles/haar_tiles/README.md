# Haar image tiles

A two-level Haar transform separates a 4×4 grayscale tile into its mean
and 15 signed contrasts. The program takes no stdin. Its two built-in
tiles are a sloping ridge and a single impulse of strength 16 in row 2,
column 3.

For a pair of samples, the transform saves their average and half their
difference. It applies the same operation across rows and down columns
of each 2×2 block, then transforms the four block averages together.
Each output section starts with the whole-tile mean and three coarse
contrasts. The next four lines give the fine contrasts of the northwest,
northeast, southwest and southeast blocks. In both scales, `x` measures
left minus right, `y` measures top minus bottom and `xy` compares the two
diagonals.

Three 4×4 rasters follow each set of coefficients.

- **Reconstructed** reproduces every original pixel.
- **Block averages** removes all fine contrasts. The impulse spreads
  evenly into four pixels of value 4 in the northeast block.
- **Directional mix** applies gains of `(1, 1/2, 0)` to coarse `(x, y, xy)`
  and `(0, 1, 1/2)` to fine contrasts. It preserves the mean and leaves
  negative values visible, including −3.5 above the impulse.

The inputs, averages and gains use small integers and fractions with
power-of-two denominators, so every result is exact in binary64.

## What this adds to the corpus

This case composes reversible two-dimensional transforms over nested
products. A pair of functions maps between pixels and a nominal coefficient
pyramid. The same polymorphic function applies a transform to four blocks
or adjusts four detail triples. Printing the coefficients before applying
either filter makes ordering and sign errors visible even when the inverse
would cancel them.
