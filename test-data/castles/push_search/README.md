# Push search

A keeper must park two crates on two goals. The keeper can walk one square
at a time and push one crate into an empty square. Each push costs one.
Walking is free. The five starting positions are fixed in
[`layouts.kio`](workdir/src/layouts.kio) and take no input.

The program prints each board with `#` for a wall, `@` for the keeper,
`$` for a crate, `.` for a goal and `*` for a crate already on a goal.
In the path, `u`, `r`, `d` and `l` mean up, right, down and left.
Uppercase letters mark pushes. `replay true` means that playing those
steps from the start respected the walls and crate positions, used the
reported push count and finished with both goals occupied.

- Turntable takes seven pushes, with long walks around the partitions.
- Threshold has a crate parked in the only doorway. Starting west of the
  door takes five pushes. Starting east takes nine because the keeper must
  push the crate into the west room and circle around it.
- Cutoff has no solution. The keeper can park the left crate but cannot
  get below the other one to push it toward the right goal.
- Parked finishes with the empty path and zero pushes.

## Why the push count is minimal

The outer queue explores one push at a time. For each pair of crate
positions, an inner breadth-first search walks the keeper's entire reachable
region and queues every legal push it encounters. All squares in that region
give access to the same pushes, so they can share a visited mark for that
pair of crates. A disconnected region still needs its own search.

The first solved entry has the fewest pushes. Walking distance only breaks
ties within each flood fill, with directions tried in up, right, down, left
order. The solver makes no claim about the total walking distance.

## What this adds to the corpus

Two nested searches use mutable queues and share immutable prefixes of a
recursive path. The solver sorts the two crate positions after each push.
A separate replay checks the path using an occupancy grid, exercising a
second representation of the same puzzle.
