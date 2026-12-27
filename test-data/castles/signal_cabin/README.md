# Signal cabin

The clockwork railway in the toy shop window has two engines, Amber and Blue.
Each pulls a single wagon. Four trips make a complete show. Get both engines
home and put all six levers down by beat **23** to win. This is a fictional
puzzle with its own rules.

## Playing the tape

Each ASCII line in `input.stdin` is one case-sensitive command. EOF scores the
show. Only a number from 1 through 9 advances the clock, one beat at a time.
Everything else happens between beats, including mistakes. `board` displays
the clock, raised levers and both trains. The same display follows each beat.
An arrow runs from the wagon to the engine. A dash stands for a vehicle
outside the scenery.

Type a lever name to toggle it. The frame starts with every lever down.

| Lever | Mechanical rule |
| --- | --- |
| `oak` | Move only with `pin` down |
| `fir` | Move only with `bolt` down |
| `pin` | Lower only with `lamp` and `lift` down |
| `bolt` | Lower only with `lamp` down |
| `lamp` | Raise only with `pin` and `bolt` up |
| `lift` | Raise only with `oak` and `pin` up |

Type a trip name to wind up the engine. It takes its trips in the order shown.
Each card gives the approach time before the engine enters the first section
and the drying time after the wagon leaves the last one.

| Engine | Trip | Approach | Sections in order | Drying |
| --- | --- | ---: | --- | ---: |
| Amber | `sun` | 2 | gate, star, inlet, sky, pier | 2 |
| Amber | `snow` | 2 | pier, inlet, hill, gate | 1 |
| Blue | `moon` | 1 | pine, star, barn, mill | 1 |
| Blue | `moss` | 1 | mill, barn, star, pine | 2 |

The gate needs `pin` up and `oak` down for sun, up for snow. Pine needs
`bolt` up and `fir` up for moon, down for moss. Star needs `lamp` up and
hill needs `lift` up. Winding requires the entire path to be clear and set.
The train holds each section and its lever settings until the wagon clears
it. Both vehicles move one section per beat. Drying holds the final section
for the indicated extra beats. Pulling the same trip again during approach
cancels the run, but the clockwork takes the card's drying time to unwind
and holds the **whole** path until then. Once the engine enters, it must
finish the trip.

Ask `?sun`, `?snow`, `?moon` or `?moss` for a shortest sequence of lever
moves that prepares a trip at the current beat. The search tries the six
levers in table order, respects both trains' locks and leaves the board
untouched. A conflict with a reserved section requires waiting. A refusal
names the first obstacle the frame found.

## Reading the result

The tape cancels a launch, tests the locks while the spring unwinds, then
runs both outward trips through star. Blue can set out while Amber is still
on stage. The return journeys overlap too. After a final test of the drying
lock, the operator restores all six levers and wins at beat 23.

## What this adds to the corpus

The same mechanical rules govern an interactive replay and a breadth-first
search over possible lever settings. The search sees a frozen instant.
The replay consumes route cards from the wagon end, so the same request
can change from impossible to possible before a trip finishes. An ordered
strip of sections models reservations, and nominal alternatives distinguish
approach, cancellation, moving vehicles and delayed release. All of this runs
on whole-line input and immutable values.
