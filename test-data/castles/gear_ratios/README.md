# Gear ratios

A test bench drives two identical three-mesh cartridges in series, with a
two-mesh transfer between them. A common shaft drives two 89-tooth output
gears. One meshes directly with the 79-tooth driver. The other gets its
motion through an 83-tooth idler.

The bench takes one reading with the input rotating clockwise (CW) and one
counterclockwise (CCW). The tooth counts, readings and calibration table live
in [bench.kio](workdir/src/bench.kio). The program reads no stdin.

## Reading the report

Each heading gives the shaft's speed relative to the input. The numerator
multiplies the driver tooth counts along the path and the denominator
multiplies the driven counts. Keeping these products unreduced shows where
the idler contributes a factor of 83 to both. The two output speeds reduce
to the same fraction, `345208382519/358795010025`.

The arrows trace input direction to local shaft direction. Every mesh
reverses rotation. The first cartridge and direct output reverse the input
after three and nine meshes. The common shaft and idler output follow it
after eight and ten.

Each mesh has two calibration pairs, one for each direction of its driven
gear. The phase and time corrections are already expressed in the input
encoder's coordinates, so they add along a path. Phase counts unwrapped
ticks with `2^60` ticks per turn. Time counts femtoseconds from the bench
epoch. For a clockwise input, the idler branch uses the idler's CCW pair
and the follower's CW pair. Together they shift the common reading by
−67,000,000,020 ticks and +1,496 fs.

## What this adds to the corpus

The gear train composes functions in series, taps intermediate shafts and
splits a single reading into two paths. Each mesh swaps the two runs before
applying its calibration, so order matters even when the speed is unchanged.
The `testapi-bigint` operations keep signed 64-bit phase and 128-bit time
alongside two unsigned 64-bit tooth products that both exceed `2^63` on
the idler path.
