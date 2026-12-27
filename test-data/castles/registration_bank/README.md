# Registration bank

An organist plays a short score on two keyboards, called manuals. The Great
plays a rank of flute pipes numbered 60 through 96. The Swell plays reeds
numbered 60 through 84. The score in `testapi/main.kio` supplies all key
presses and changes of registration. There is no stdin or random seed.

Each manual has two stops that share one rank. For key *n* the 8' stop
requests pipe *n* and the 4' stop requests *n* + 12. A request beyond the
last pipe falls silent. The Swell to Great coupler lets a key on the Great
play the Swell stops as well. A pipe sounds for as long as any route to it
is active.

Two piston buttons store the stops and coupler for the verse and chorus.
The organist can change a stored stop without disturbing the live settings.
Editing or recalling an empty piston does nothing. A latch keeps one
manual's stops through recalls while the coupler still follows the piston.
Keys stay held throughout these changes.

## Reading the performance

Each line names the action, lists changes to the pipes, then counts all
sounding pipes and all active claims on them. A `+` opens a valve, a `-`
closes it, and a `~` changes which routes hold it open. A suffix like `x4`
gives the new number of claims when several routes share a pipe.

- With keys 60 and 72 down on both manuals, drawing the Swell 4' stop
  produces `~R72x4`. Both 8' routes from key 72 and both 4' routes from
  key 60 share the reed.
- The first verse recall shows `~F72`. Great 72 takes over from Great 60
  with a single claim on each side of the change.
- The final run crosses the end of the reed rank. Great 73 opens flute 85,
  while reed 85 is out of range.

The last release leaves both ranks silent after 21 attacks, 21 releases
and 20 changes of ownership under open valves.

## What this adds to the corpus

The optics library connects a live instrument to editable snapshots.
Composed lenses address a stop, a latch or a single note in a
function-valued keyboard. A prism changes only programmed pistons.
After each gesture a loop scans physical pipes in pitch order and compares
the old and new sets of routes. Keeping the identities of those routes
lets the score distinguish a transfer at constant demand from a new attack.
